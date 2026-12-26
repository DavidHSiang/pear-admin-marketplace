import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import {
    existsSync,
    mkdirSync,
    symlinkSync,
    mkdtempSync,
    readFileSync,
    readdirSync,
    renameSync,
    rmSync,
    statSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { fallback } from '../../tools/backup.mjs';
import { catalogPath, init, listen, run, secret, sha256 } from './market.mjs';
import { setTimeout as delay } from 'node:timers/promises';
import { sql, withPortal } from './portal.mjs';
import { authorWorkspace, removePackage, staff, submitVersion } from './publishing.mjs';

const tool = resolve(import.meta.dirname, '../../tools/backup.mjs');
const log = '/marketplace/packages/sqlite/log-2.0.0-sqlite.zip';
const realip = '/marketplace/packages/sqlite/realip-2.0.0-sqlite.zip';
const hello = '/marketplace/packages/mysql/helloworld-2.0.0-mysql.zip';
const alias = '/marketplace/packages/sqlite/helloworld-2.0.0-sqlite.zip';

function invoke(market, args, expected = 0) {
    const alternate = 'postgres://invalid@127.0.0.1:1/unused';
    const env = { ...market.service, MARKET_BINARY: market.binary, DB_WRITE_URL: alternate, DB_READ_HOSTS: alternate };
    const result = spawnSync(process.execPath, [tool, ...args, '--writes-paused'], {
        env,
        cwd: market.cwd,
        timeout: 120000,
        encoding: 'utf8',
    });
    assert.ok(![env.DATABASE_URL, env.APP_KEY].some((value) => (result.stdout + result.stderr).includes(value)));
    assert.equal(result.status, expected, args[0] + ' ' + result.stderr);
    if (!expected) return JSON.parse(result.stdout);
}

async function restoredHttp(market, draft) {
    const socket = createServer();
    const port = await listen(socket);
    await socket[Symbol.asyncDispose]();
    const origin = 'http://127.0.0.1:' + port;
    const server = spawn(market.binary, ['serve', '--host', '127.0.0.1', '--port', String(port)], {
        cwd: market.cwd,
        env: market.service,
        stdio: 'ignore',
    });
    await once(server, 'spawn');
    try {
        for (let attempt = 0; attempt < 100; attempt++) {
            if (
                await fetch(origin + '/up')
                    .then((r) => r.ok)
                    .catch(() => false)
            )
                break;
            await delay(50);
        }
        for (const path of [log, hello, alias]) {
            assert.equal((await fetch(origin + path, { method: 'HEAD' })).status, 410);
        }
        assert.equal((await fetch(origin + '/marketplace/packages/' + draft)).status, 404);
        const response = await fetch(origin + catalogPath);
        assert.equal(response.status, 200);
        const catalog = await response.json();
        for (const key of ['realip', 'log']) {
            const item = catalog.plugins.find((item) => item.id === key);
            assert.ok(item.downloads.mysql);
            assert.ok(!item.downloads.sqlite);
        }
        assert.ok(!catalog.plugins.some((item) => item.id === 'orchard'));
    } finally {
        if (server.exitCode === null && server.signalCode === null) {
            const closed = once(server, 'close');
            server.kill();
            await closed;
        }
    }
}

async function publicChecks(t, market, output, digest, ledger, original) {
    const host = createServer((_, res) => res.writeHead(200, { 'content-type': 'text/html' }).end('<body></body>'));
    const parent = 'http://localhost:' + (await listen(host));
    const server = createServer(await fallback(output, digest, ledger, [parent]));
    const origin = 'http://127.0.0.1:' + (await listen(server));
    try {
        const catalog = await (await fetch(origin + catalogPath)).json();
        const dict = catalog.plugins.find((item) => item.id === 'dict').downloads.sqlite;
        for (const path of [
            log,
            realip,
            hello,
            alias,
            '/manifest.json',
            '/marketplace/private',
            '/marketplace/quarantine',
        ]) {
            assert.equal((await fetch(origin + path)).status, 404, path);
        }
        const entry = origin + '/marketplace/index.html?db=sqlite';
        const page = await market.pageFor();
        await page.goto(entry);
        const embedded = await market.pageFor();
        await embedded.goto(parent);
        await embedded.evaluate((src) => {
            const frame = document.createElement('iframe');
            frame.src = src;
            frame.width = '850';
            frame.height = '680';
            document.body.appendChild(frame);
        }, entry + '&embed=1');
        for (const [tab, root] of [
            [page, page],
            [embedded, embedded.frameLocator('iframe')],
        ]) {
            const link = root.getByRole('link', { name: '下载 ZIP · 数据字典 · SQLite', exact: true });
            const [file] = await Promise.all([tab.waitForEvent('download'), link.click()]);
            assert.equal(file.url(), origin + '/marketplace/' + dict.file);
            assert.equal(sha256(readFileSync(await file.path())), dict.sha256);
        }
        const result = await init({ ...market, origin, requests: [] });
        assert.equal(result.code, 0, '静态站原版 CLI 安装失败');
        assert.ok(result.output.includes('正在获取插件 dict v2.0.0 (sqlite)'));
        for (const [path, bytes] of market.expected.files)
            assert.deepEqual(readFileSync(join(market.target, 'plugins/dict', path)), bytes);
        t.diagnostic('公开站、嵌入页与原版向导核对通过，SQLite dict ' + dict.sha256);
        await removePackage(original, '/marketplace/' + dict.file);
        assert.equal((await fetch(origin + catalogPath)).status, 503);
        assert.equal((await fetch(origin + '/marketplace/' + dict.file)).status, 503);
        await assert.rejects(fallback(output, digest, ledger, [parent]));
    } finally {
        await server[Symbol.asyncDispose]();
        await host[Symbol.asyncDispose]();
    }
}

async function recover(t, market, dir) {
    const ledger = market.service.MARKET_DISABLE_DIR;
    const backup = join(dir, 'backup');
    const prior = join(dir, 'initial-journal');
    const latest = join(dir, 'latest');
    const storage = join(dir, 'restored');
    const output = join(dir, 'export');
    const database = 'pear_market_restore_' + secret();
    const source = new URL(market.service.DATABASE_URL);
    const pg = {
        ...market.env,
        PGHOST: source.hostname,
        PGPORT: source.port || '5432',
        PGUSER: decodeURIComponent(source.username),
        PGPASSWORD: decodeURIComponent(source.password),
    };
    const target = new URL(source);
    target.pathname = '/' + database;
    const service = { ...market.service, MARKET_STORAGE: storage, DATABASE_URL: target.href };
    const restoreMarket = { ...market, service };
    const operator = await staff(market, 'operator');
    const submission = await submitVersion(market, await authorWorkspace(market), '0.1.0');
    const draft = sql(market, 'select private_key from revision_variants limit 1');
    await market.stopWorker();
    const sandbox = join(dir, 'public-test');
    const exposed = join(sandbox, 'storage/app/public');
    mkdirSync(join(sandbox, 'storage/app'), { recursive: true });
    for (const name of ['public', 'storage/app/public']) {
        invoke({ ...market, cwd: sandbox }, ['journal', '--output', join(sandbox, name)], 1);
        assert.ok(!existsSync(join(sandbox, name)));
    }
    mkdirSync(exposed);
    const alias = join(sandbox, 'alias');
    symlinkSync(exposed, alias, 'dir');
    invoke({ ...market, cwd: sandbox }, ['journal', '--output', join(alias, 'copy')], 1);
    assert.ok(!existsSync(join(alias, 'copy')));
    const archive = invoke(market, ['save', '--output', backup, '--journal', prior]);
    assert.equal(archive.sequence, 0);
    assert.equal(statSync(backup).mode & 0o077, 0);
    await removePackage(operator, log, '下架');
    await removePackage(operator, hello);
    const current = invoke(market, ['journal', '--output', latest]);
    assert.equal(current.sequence, 2);
    function restore(
        journal,
        expected = 1,
        digest = archive.manifestSha256,
        journalDigest = current.journalSha256,
        location = storage,
    ) {
        return invoke(
            { ...market, service: { ...market.service, MARKET_STORAGE: location } },
            [
                'restore',
                '--input',
                backup,
                '--journal',
                journal,
                '--database',
                database,
                '--digest',
                digest,
                '--journal-digest',
                journalDigest,
                '--actor',
                'operator',
                '--reason',
                '本机还原演练',
            ],
            expected,
        );
    }
    try {
        restore(prior);
        restore(latest, 1, archive.manifestSha256, archive.journalSha256);
        restore(latest, 1, '0'.repeat(64));
        for (const path of [
            join(ledger, 'head.json'),
            join(latest, 'decisions/event-00000000000000000001.json'),
            join(backup, 'private/quarantine', draft),
        ]) {
            const hold = join(dir, 'hold');
            renameSync(path, hold);
            try {
                restore(latest);
            } finally {
                renameSync(hold, path);
            }
        }
        assert.equal(sql(market, "SELECT count(*) FROM pg_database WHERE datname='" + database + "'"), '0');
        const start = performance.now();
        const summary = restore(latest, 0);
        t.diagnostic(
            '隔离还原和核对耗时 ' +
                ((performance.now() - start) / 1000).toFixed(2) +
                ' 秒，当前禁用序号 ' +
                summary.sequence,
        );
        assert.equal(summary.sequence, 2);
        assert.ok(summary.generation > archive.generation + 1);
        const query = (input) =>
            run('psql', ['-X', '-qAtw', '-v', 'ON_ERROR_STOP=1'], { env: { ...pg, PGDATABASE: database }, input })
                .toString()
                .trim();
        assert.equal(
            query("select count(*) from audit_events where action in ('restored','delisted','withdrawn')"),
            '3',
        );
        assert.equal(query("select count(*) from plugin_revisions where state='submitted'"), '1');
        assert.equal(sha256(readFileSync(join(storage, 'quarantine', draft))), submission.sha);
        restore(latest);
        restore(latest, 1, archive.manifestSha256, current.journalSha256, join(dir, 'fresh-second-volume'));
        assert.equal(query("select count(*) from audit_events where action='restored'"), '1');
        const staged = join(storage, 'quarantine', draft);
        const held = join(dir, 'original');
        renameSync(staged, held);
        try {
            invoke(restoreMarket, ['export', '--output', output], 1);
            assert.ok(!existsSync(output));
        } finally {
            renameSync(held, staged);
        }
        await restoredHttp(restoreMarket, draft);
        const exported = invoke(restoreMarket, ['export', '--output', output]);
        assert.equal(exported.sequence, 2);
        assert.equal(exported.catalog_sha256, summary.catalog_sha256);
        const site = join(output, 'site');
        for (const file of readdirSync(site, { recursive: true })) {
            assert.ok(!file.includes('quarantine') && !file.includes(draft));
            if (file.endsWith('.zip')) assert.notEqual(sha256(readFileSync(join(site, file))), submission.sha);
        }
        assert.ok(existsSync(join(site, 'marketplace/index.html')));
        await publicChecks(t, restoreMarket, output, exported.manifestSha256, ledger, operator);
    } finally {
        run('dropdb', ['-w', '--if-exists', '--maintenance-db', source.pathname.slice(1), database], { env: pg });
    }
}

test('isolated database restore, journal catch-up and guarded static fallback', { timeout: 420000 }, async (t) => {
    const root = mkdtempSync(join(tmpdir(), 'market-recovery-'));
    try {
        await withPortal((market) => recover(t, market, root), { MARKET_DISABLE_DIR: join(root, 'live') });
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
});
