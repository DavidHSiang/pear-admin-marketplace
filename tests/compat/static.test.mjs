import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
    mkdirSync,
    mkdtempSync,
    readFileSync,
    readdirSync,
    renameSync,
    rmSync,
    symlinkSync,
    writeFileSync,
} from 'node:fs';
import { createServer, request } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { test } from 'node:test';
import { chromium } from 'playwright-core';
import { staticSite } from '../../tools/static.mjs';

const index = '/marketplace/index.html';
const catalog = '/marketplace/catalog.json';
const archive = resolve(process.env.PEAR_MARKET_ARCHIVE);
const digest = (bytes) => createHash('sha256').update(bytes).digest('hex');
const original = (file) => execFileSync('unzip', ['-p', archive, file], { maxBuffer: 64 * 1024 * 1024 });

function setup(root) {
    assert.equal(digest(readFileSync(archive)), '1675ddfb5a853b14b1338b99d22ad28828255b395fbd825103febe9c0ecf7409');
    const out = join(root, 'marketplace');
    mkdirSync(out);
    const data = original('catalog.json');
    const entries = JSON.parse(data);
    writeFileSync(join(out, 'catalog.json'), data);
    const dict = entries.plugins.find((plugin) => plugin.id === 'dict');
    for (const item of [...Object.values(dict.downloads), entries.connector]) {
        const path = join(out, item.file);
        mkdirSync(dirname(path), { recursive: true });
        writeFileSync(path, original(item.file));
    }
    execFileSync('npm', ['run', 'build:static', '--', '--outDir', out], { stdio: 'pipe', timeout: 60000 });
    assert.deepEqual(readdirSync(out).sort(), ['assets', 'catalog.json', 'index.html', 'packages']);
    const assets = readdirSync(join(out, 'assets'));
    assert.ok(assets.some((path) => path.endsWith('.js')) && assets.some((path) => path.endsWith('.css')));
    for (const path of assets) {
        assert.match(path, /^[\w.-]+\.(js|css)$/);
        assert.doesNotMatch(
            readFileSync(join(out, 'assets', path), 'utf8'),
            /\/developer|\/reviews|\/operations|\/login|\/register|开发者中心/,
        );
    }
    writeFileSync(join(root, 'manifest.json'), 'private');
    writeFileSync(join(out, 'assets', 'private.js'), 'private');
    writeFileSync(join(out, 'packages/sqlite/private.zip'), 'private');
    return dict;
}

async function start(t, handler) {
    const server = createServer(handler);
    await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
    t.after(() => server[Symbol.asyncDispose]());
    return 'http://127.0.0.1:' + server.address().port;
}

function raw(origin, path, method = 'GET') {
    return new Promise((resolve, reject) => {
        request(origin, { path, method }, (res) => {
            const parts = [];
            res.on('data', (chunk) => parts.push(chunk));
            res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, data: Buffer.concat(parts) }));
            res.on('error', reject);
        })
            .on('error', reject)
            .end();
    });
}

test('static recovery site', { timeout: 120000 }, async (t) => {
    const root = mkdtempSync(join(tmpdir(), 'pear-static-'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    const dict = setup(root);
    let origin;
    const parent = await start(t, (_req, res) => {
        res.writeHead(200, { 'Content-Type': 'text/html' });
        res.end('<iframe src="' + origin + index + '?embed=1&amp;db=sqlite"></iframe>');
    });
    origin = await start(t, staticSite(root, [parent]));
    const zip = '/marketplace/' + dict.downloads.sqlite.file;

    await t.test('allows only the public entry, referenced assets, current catalog and registered ZIPs', async () => {
        const json = await raw(origin, catalog);
        assert.equal(json.status, 200);
        assert.deepEqual(json.data, original('catalog.json'));
        for (const path of [zip, '/marketplace/packages/marketplace-1.0.0.zip']) {
            const response = await raw(origin, path);
            assert.equal(response.status, 200);
            assert.equal(response.headers['content-type'], 'application/zip');
            assert.equal(response.headers['cache-control'], 'no-store');
            assert.equal(response.headers['x-content-type-options'], 'nosniff');
            assert.deepEqual(response.data, original(path.slice('/marketplace/'.length)));
            const head = await raw(origin, path, 'HEAD');
            assert.equal(head.status, 200);
            assert.equal(head.headers['content-length'], String(response.data.length));
            assert.equal(head.data.length, 0);
        }
        for (const path of [
            '/',
            '/developer',
            '/manifest.json',
            '/marketplace/../manifest.json',
            '/marketplace/%2e%2e/manifest.json',
            '/marketplace/.env',
            '/marketplace/assets/private.js',
            '/marketplace/packages/sqlite/private.zip',
            '/marketplace//index.html',
            '/marketplace/%69ndex.html',
            zip + '?embed=1',
            catalog + '?db=mysql',
        ]) {
            const denied = await raw(origin, path);
            assert.equal(denied.status, 404, path);
            assert.equal(denied.data.length, 0);
            assert.equal(denied.headers['cache-control'], 'no-store');
        }
        assert.equal((await raw(origin, zip, 'POST')).status, 405);
    });

    await t.test('grants frame permissions only to exact trusted origins with an unambiguous database', async () => {
        for (const query of [
            '',
            '?db=mysql',
            '?embed=1',
            '?embed=true&db=mysql',
            '?embed=1&db=unknown',
            '?embed=1&db=mysql&%64b=mysql',
            '?embed=1&%65mbed=1&db=sqlite',
        ]) {
            const { headers } = await raw(origin, index + query);
            assert.match(headers['content-security-policy'], /frame-ancestors 'none'/);
            assert.equal(headers['x-frame-options'], 'DENY');
        }
        const query = '?db=mysql&embed=1';
        const { headers } = await raw(origin, index + query);
        assert.ok(headers['content-security-policy'].endsWith('frame-ancestors ' + parent));
        assert.equal(headers['x-frame-options'], undefined);
        const invalid = await start(t, staticSite(root, [parent, 'https://*.example.org']));
        assert.equal((await raw(invalid, index + query)).headers['x-frame-options'], 'DENY');
    });

    await t.test(
        'runs the real browser page and embedded locked driver without private portal navigation',
        async () => {
            const browser = await chromium.launch();
            try {
                const page = await browser.newPage({ locale: 'zh-CN', viewport: { width: 360, height: 780 } });
                page.setDefaultTimeout(10000);
                const errors = [];
                page.on('pageerror', (error) => errors.push(error.name));
                await page.goto(origin + index);
                await page.getByRole('combobox', { name: '项目数据库' }).selectOption('sqlite');
                assert.equal(await page.getByRole('link', { name: '开发者中心' }).count(), 0);
                await page.getByRole('link', { name: '数据字典', exact: true }).first().click();
                const download = page.getByRole('link', { name: '下载 ZIP · 数据字典 · SQLite' });
                assert.equal(await download.getAttribute('href'), zip);
                await page.goto(origin + index + '?db=sqlite&db=mysql&embed=1');
                await page.getByRole('alert').getByText('无法确认项目数据库，请从后台重新打开').waitFor();
                await page.goto(parent);
                const frame = page.frameLocator('iframe');
                await frame.getByText('项目数据库 · SQLite', { exact: true }).waitFor();
                assert.equal(await frame.getByRole('combobox').count(), 0);
                assert.equal(
                    await frame.getByRole('link', { name: '下载 ZIP · 数据字典 · SQLite' }).getAttribute('href'),
                    zip,
                );
                assert.deepEqual(errors, []);
            } finally {
                await browser.close();
            }
        },
    );

    await t.test('rejects changed bytes and symlinks even when the target has the valid hash', async () => {
        const file = join(root, zip);
        const bytes = readFileSync(file);
        writeFileSync(file, Buffer.alloc(bytes.length));
        assert.equal((await raw(origin, zip)).status, 503);
        const hidden = join(root, 'private.zip');
        writeFileSync(hidden, bytes);
        symlinkSync(hidden, join(root, 'temporary-link'));
        renameSync(join(root, 'temporary-link'), file);
        assert.equal((await raw(origin, zip)).status, 503);
        const dir = join(root, 'marketplace/packages/mysql');
        renameSync(dir, join(root, 'private'));
        symlinkSync(join(root, 'private'), dir);
        assert.equal((await raw(origin, '/marketplace/' + dict.downloads.mysql.file)).status, 503);
    });
});
