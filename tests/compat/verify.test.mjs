import assert from 'node:assert/strict';
import { execFileSync, execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:https';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { promisify } from 'node:util';
import { certificate } from './tls.mjs';
import { verifyMarket } from '../../tools/verify-market.mjs';

const archive = resolve(process.env.PEAR_MARKET_ARCHIVE);
const catalogPath = '/marketplace/catalog.json';
const sensitive = 'private-test-fragment';
const extract = (path) => execFileSync('unzip', ['-p', archive, path], { maxBuffer: 64 * 1024 * 1024 });

function fixture() {
    const catalog = extract('catalog.json');
    const { plugins, connector } = JSON.parse(catalog);
    const packages = [...plugins.flatMap((plugin) => Object.values(plugin.downloads)), connector];
    const files = new Map([[catalogPath, catalog]]);
    for (const item of packages) files.set('/marketplace/' + item.file, extract(item.file));
    return files;
}

function response(res, path, body, headers = {}) {
    res.writeHead(200, {
        'Content-Type': path === catalogPath ? 'application/json; charset=utf-8' : 'application/zip',
        'Content-Length': body.length,
        'Cache-Control': 'no-store',
        ...headers,
    });
    res.end(body);
}

test('verify a fixed release over loopback TLS', { timeout: 90000 }, async (t) => {
    const dir = mkdtempSync(join(tmpdir(), 'pear-verify-'));
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    const { key, cert, ca, caPath } = await certificate(dir);
    const files = fixture();
    const requests = [];
    let override;
    const server = createServer({ key, cert }, (req, res) => {
        const path = req.url;
        requests.push(path);
        if (req.method !== 'GET' || req.headers.authorization || req.headers.cookie || !files.has(path))
            return res.writeHead(400).end();
        const body = files.get(path);
        if (override?.path === path) return override.reply(res, body);
        response(res, path, body);
    });
    await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
    t.after(() => server[Symbol.asyncDispose]());
    const origin = 'https://127.0.0.1:' + server.address().port;
    const options = { origin, archive, ca };
    const first = [...files.keys()][1];
    const last = [...files.keys()].at(-1);

    await t.test('compares the catalog, all driver variants and the separate connector', async () => {
        const result = await verifyMarket(options);
        assert.equal(result.plugins, 10);
        assert.equal(result.packages, 31);
        assert.equal(result.catalog_sha256, '8f78a0d9ec135faf2f4cb2e916586f74baacabc1c2392cb55026641f1b162979');
        assert.equal(result.files.length, 32);
        assert.equal(requests.length, files.size);
        assert.deepEqual(new Set(requests), new Set(files.keys()));
        for (const { path, size, sha256 } of result.files) {
            const file = files.get(path);
            assert.equal(size, file.length);
            assert.equal(sha256, createHash('sha256').update(file).digest('hex'));
        }
    });

    const expectFailure = async (input, pattern, expectedPath) => {
        requests.length = 0;
        await assert.rejects(verifyMarket({ ...options, ...input }), (error) => {
            assert.ok(!error.message.includes(sensitive));
            assert.ok(!error.message.includes(dir));
            assert.match(error.message, pattern);
            if (expectedPath) assert.ok(error.message.includes(expectedPath));
            return true;
        });
    };

    await t.test(
        'refuses untrusted origins, credentials, alternate paths and unpinned archives before GET',
        async () => {
            for (const value of [
                origin.replace('https:', 'http:'),
                'https://example.test',
                'https://127.0.0.1.evil.test',
                origin + '/marketplace',
                origin + '?' + sensitive,
                origin + '#' + sensitive,
                origin.replace('//', '//' + sensitive + '@'),
                origin.replace('127.0.0.1', '127.1'),
                origin + '/../',
            ]) {
                await expectFailure({ origin: value }, /HTTPS/);
                assert.equal(requests.length, 0);
            }
            const altered = join(dir, sensitive);
            writeFileSync(altered, 'changed');
            await expectFailure({ archive: altered }, /归档/);
            assert.equal(requests.length, 0);
            await expectFailure({ timeout: -1 }, /超时/);
            const other = await certificate(dir);
            await expectFailure({ ca: other.ca }, /TLS|证书/);
            assert.equal(requests.length, 0);
        },
    );

    async function rejectAt(path, reply, pattern, options = {}) {
        override = { path, reply };
        try {
            await expectFailure(options, pattern, path);
            assert.equal(requests.at(-1), path);
        } finally {
            override = undefined;
        }
    }

    await t.test('rejects changed versions and untrusted package paths without following them', async () => {
        for (const field of ['version', 'file']) {
            await rejectAt(
                catalogPath,
                (res, body) => {
                    const data = JSON.parse(body);
                    if (field === 'version') data.plugins[0].version = '2.0.0';
                    else data.plugins[0].downloads.sqlite.file = 'https://example.test/' + sensitive;
                    response(res, catalogPath, Buffer.from(JSON.stringify(data, null, 2)));
                },
                new RegExp(field),
            );
            assert.deepEqual(requests, [catalogPath]);
        }
    });

    await t.test('stops at redirects, missing files, incorrect headers and truncated connections', async () => {
        await rejectAt(catalogPath, (res) => res.writeHead(302, { location: origin + '/' + sensitive }).end(), /302/);
        assert.deepEqual(requests, [catalogPath]);
        await rejectAt(first, (res) => res.writeHead(404).end(sensitive), /404/);
        await rejectAt(
            catalogPath,
            (res, body) => response(res, catalogPath, body, { 'Content-Type': 'text/html' }),
            /Content-Type/,
        );
        await rejectAt(
            first,
            (res, body) => response(res, first, body, { 'Cache-Control': 'public' }),
            /Cache-Control/,
        );
        await rejectAt(
            first,
            (res, body) => response(res, first, body, { 'Content-Length': body.length - 1 }),
            /长度|Content-Length|响应/,
        );
        await rejectAt(first, (res) => res.destroy(), /连接|响应/);
    });

    await t.test('checks actual lengths and bytes, including the last connector', async () => {
        await rejectAt(first, (res, body) => response(res, first, body.subarray(1)), /长度|Content-Length/);
        await rejectAt(
            last,
            (res, body) => {
                const copy = Buffer.from(body);
                copy[0] ^= 1;
                response(res, last, copy);
            },
            /SHA-256/,
        );
    });

    await t.test('times out on a response that never finishes', async () => {
        await rejectAt(
            catalogPath,
            (res) => {
                res.writeHead(200, {
                    'Content-Type': 'application/json',
                    'Cache-Control': 'no-store',
                    'Content-Length': files.get(catalogPath).length,
                });
                res.write('{');
            },
            /超时/,
            { timeout: 500 },
        );
    });

    await t.test('CLI accepts a CA file and emits only a public manifest', async () => {
        const { stdout } = await promisify(execFile)(process.execPath, ['tools/verify-market.mjs'], {
            env: {
                PATH: process.env.PATH,
                PEAR_MARKET_ARCHIVE: archive,
                PEAR_CANDIDATE_ORIGIN: origin,
                PEAR_CANDIDATE_CA: caPath,
            },
        });
        assert.ok(!stdout.includes(dir));
        assert.equal(JSON.parse(stdout).files.length, 32);
    });
});
