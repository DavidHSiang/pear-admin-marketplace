import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { run, sha256 } from './market.mjs';
import { sql, withPortal } from './portal.mjs';
import { authorWorkspace, publish, removePackage, staff, submitVersion } from './publishing.mjs';
import { wizard } from './wizard.mjs';

function rollback(market, id, expected) {
    const options = { cwd: market.cwd, env: market.service };
    const rollback = (...args) => run(market.binary, ['marketplace:rollback', id, ...args], options).toString();
    const line = rollback('--dry-run');
    const preview = line.match(/snapshot=(\d+) generation=(\d+) catalog_sha256=([0-9a-f]{64})/);
    assert.ok(preview, '回退预检未输出代次和目标摘要');
    assert.equal(preview[1], id);
    assert.equal(preview[3], expected);
    rollback(
        '--activate',
        '--generation',
        preview[2],
        '--catalog-sha256',
        preview[3],
        '--actor',
        'local-admin',
        '--reason',
        '原版向导在途回退演练',
    );
    assert.equal(sql(market, 'select snapshot_id from current_snapshot'), id);
    assert.equal(sql(market, 'select generation from current_snapshot'), String(Number(preview[2]) + 1));
}

async function verifyDownload(market, path, zip) {
    const response = await fetch(market.origin + path, { redirect: 'error' });
    assert.equal(response.status, 200);
    assert.match(response.headers.get('cache-control'), /no-store/);
    assert.equal(sha256(Buffer.from(await response.arrayBuffer())), zip.sha);
}

function verifyProject(market, name, zip) {
    const plugins = join(market.cwd, name, 'plugins');
    assert.deepEqual(JSON.parse(readFileSync(join(plugins, 'enabled.json'))), [zip.key]);
    for (const file of ['plugin.toml', 'src/mod.rs']) {
        const source = run('unzip', ['-p', zip.path, zip.key + '/' + file]);
        assert.deepEqual(readFileSync(join(plugins, zip.key, file)), source);
    }
}

async function cachedGet(page, path) {
    return page.evaluate(async (url) => {
        const response = await fetch(url, { cache: 'force-cache', redirect: 'error' });
        const bytes = await response.arrayBuffer();
        return {
            status: response.status,
            size: bytes.byteLength,
            cache: response.headers.get('cache-control'),
        };
    }, path);
}

test(
    'v2.2.0 retains A and B across rollback but refuses a withdrawn historical package',
    { timeout: 420000 },
    async (t) => {
        await withPortal(async (market) => {
            const sessions = [];
            const context = await authorWorkspace(market);
            const reviewer = await staff(market, 'reviewer');
            const operator = await staff(market, 'operator');
            const open = async (name) => {
                const session = await wizard(market, market.browser, { name, plugin: context.key });
                sessions.push(session);
                return session;
            };
            try {
                const a = await submitVersion(market, context, '0.1.0');
                const pathA = await publish(market, reviewer, a);
                const id = sql(market, 'select snapshot_id from current_snapshot');
                const original = await fetch(market.origin + '/marketplace/catalog.json');
                const digest = sha256(Buffer.from(await original.arrayBuffer()));
                const first = await open('market-first');
                const b = await submitVersion(market, context, '0.2.0');
                const pathB = await publish(market, reviewer, b);
                assert.notEqual(pathA, pathB);
                const second = await open('market-second');
                const stale = await open('market-stale');
                rollback(market, id, digest);
                const restored = await fetch(market.origin + '/marketplace/catalog.json');
                assert.equal(sha256(Buffer.from(await restored.arrayBuffer())), digest);
                await verifyDownload(market, pathA, a);
                await verifyDownload(market, pathB, b);
                await first.submit();
                await second.submit();
                verifyProject(market, 'market-first', a);
                verifyProject(market, 'market-second', b);
                const page = await market.pageFor();
                await page.goto('/');
                const warm = await cachedGet(page, pathB);
                assert.deepEqual(warm, { status: 200, size: b.bytes.length, cache: 'no-store' });
                await removePackage(operator, pathB);
                const denied = await cachedGet(page, pathB);
                assert.equal(denied.status, 410);
                assert.match(denied.cache, /no-store/);
                assert.ok(denied.size < b.bytes.length);
                for (const method of ['GET', 'HEAD']) {
                    const response = await fetch(market.origin + pathB, {
                        method,
                        redirect: 'error',
                    });
                    assert.equal(response.status, 410);
                    assert.match(response.headers.get('cache-control'), /no-store/);
                }
                await stale.submit(true);
                await verifyDownload(market, pathA, a);
                t.diagnostic('A → B → A 通过，两个向导分别安装原包。B 撤回后，旧地址、热缓存和在途向导均无法取得 B。');
            } finally {
                await Promise.all(sessions.map((session) => session.close()));
            }
        });
    },
);
