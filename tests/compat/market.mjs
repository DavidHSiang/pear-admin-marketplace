import assert from 'node:assert/strict';
import { execFile, spawn, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { homedir, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';

const host = '127.0.0.1';
const catalogPath = '/marketplace/catalog.json';
const drivers = ['postgres', 'mysql', 'sqlite'];
const cli = resolve(required('PEAR_ADMIN_CLI'));
const archive = resolve(required('PEAR_MARKET_ARCHIVE'));
const database = required('DATABASE_URL');
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const secret = () => randomBytes(16).toString('hex');
let binary;

function required(name) {
    const value = process.env[name];
    assert.ok(value?.trim(), '请设置 ' + name);
    return value;
}

function run(file, args, options = {}) {
    const result = spawnSync(file, args, {
        env: { PATH: process.env.PATH },
        timeout: 30_000,
        maxBuffer: 8 * 1024 * 1024,
        ...options,
    });
    if (result.error) throw result.error;
    assert.equal(result.status, 0, file + ' ' + args[0] + ' 执行失败');
    return result.stdout;
}

function prepareMarket() {
    if (binary) return;
    assert.ok(Number(process.versions.node.split('.')[0]) >= 24, '需使用 Node.js 24 或更新版本');
    const version = run(cli, ['--version']).toString().trim();
    if (process.env.PEAR_THEME_CLI === '1') assert.match(version, /^pear-admin-laravel 2\.[0-9]+\.[0-9]+/);
    else assert.equal(version, 'pear-admin-laravel 2.2.0');
    assert.equal(sha256(readFileSync(archive)), '1675ddfb5a853b14b1338b99d22ad28828255b395fbd825103febe9c0ecf7409');
    const build = run('cargo', ['build', '--locked', '--bin', 'pear-admin-marketplace', '--message-format=json'], {
        cwd: resolve(import.meta.dirname, '../..'),
        env: { ...process.env, DATABASE_URL: undefined },
        timeout: 600_000,
    });
    binary = build
        .toString()
        .trim()
        .split('\n')
        .map((line) => JSON.parse(line))
        .find((event) => event.target?.name === 'pear-admin-marketplace' && event.executable)?.executable;
    assert.ok(binary, '未找到本仓库编译的市场程序');
}

function original(driver, cwd) {
    const catalog = run('unzip', ['-p', archive, 'catalog.json']);
    assert.equal(catalog.length, 9298);
    assert.equal(sha256(catalog), '8f78a0d9ec135faf2f4cb2e916586f74baacabc1c2392cb55026641f1b162979');
    const dict = JSON.parse(catalog).plugins.find((item) => item.id === 'dict');
    const download = dict.downloads[driver];
    const zip = run('unzip', ['-p', archive, download.file]);
    assert.equal(zip.length, download.size);
    assert.equal(sha256(zip), download.sha256);
    const file = join(cwd, 'dict.zip');
    writeFileSync(file, zip);
    const files = ['plugin.toml', 'src/mod.rs', 'database/migrations/2026_12_15_000001_create_dict_tables.sql'];
    return {
        files: files.map((path) => [path, run('unzip', ['-p', file, 'dict/' + path])]),
        requests: [
            { path: catalogPath, status: 200, bytes: catalog.length, sha256: sha256(catalog) },
            { path: '/marketplace/' + download.file, status: 200, bytes: zip.length, sha256: sha256(zip) },
        ],
    };
}

function temporaryDatabase(env) {
    assert.ok(URL.canParse(database), 'DATABASE_URL 应指向独立 PostgreSQL 测试库');
    const url = new URL(database);
    assert.ok(
        ['postgres:', 'postgresql:'].includes(url.protocol) &&
            /^[a-z_][\w-]*$/i.test(url.pathname.slice(1)) &&
            (['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname) ||
                /(^|[_-])test([_-]|$)/i.test(url.pathname.slice(1))),
        'DATABASE_URL 应指向独立 PostgreSQL 测试库，例如 pear_market_test',
    );
    url.searchParams.delete('dbname');
    const options = ['sslmode', 'sslrootcert', 'sslcert', 'sslkey', 'application_name'];
    assert.ok(
        [...url.searchParams.keys()].every((key) => options.includes(key)),
        '测试库仅支持 TLS 及 application_name 连接选项',
    );
    const db = 'pear_market_test_' + secret();
    const admin = {
        ...env,
        PGHOST: url.hostname.replace(/^\[|\]$/g, ''),
        PGPORT: url.port || '5432',
        PGUSER: decodeURIComponent(url.username),
        PGPASSWORD: decodeURIComponent(url.password),
        PGCONNECT_TIMEOUT: '5',
        PGSSLMODE: url.searchParams.get('sslmode') ?? undefined,
        PGSSLROOTCERT: url.searchParams.get('sslrootcert') ?? undefined,
        PGSSLCERT: url.searchParams.get('sslcert') ?? undefined,
        PGSSLKEY: url.searchParams.get('sslkey') ?? undefined,
    };
    const args = ['-w', '--maintenance-db', url.pathname.slice(1), db];
    run('createdb', args, { env: admin });
    url.pathname = '/' + db;
    return { url: url.href, drop: () => run('dropdb', args, { env: admin }) };
}

async function listen(server) {
    server.listen(0, host);
    await once(server, 'listening');
    return server.address().port;
}

async function withMarket(driver, check, config = {}) {
    prepareMarket();
    const cwd = mkdtempSync(join(tmpdir(), 'pear-market-cli-'));
    const env = { PATH: process.env.PATH, HOME: cwd, TMPDIR: cwd };
    let db;
    let server;
    try {
        // 原版 init 会运行 cargo update。仅共享 registry 缓存，隔离 Cargo 配置和凭据。
        symlinkSync(
            join(process.env.CARGO_HOME ?? join(homedir(), '.cargo'), 'registry'),
            join(cwd, 'registry'),
            'dir',
        );
        for (const folder of ['resources', 'public']) {
            symlinkSync(resolve(import.meta.dirname, '../..', folder), join(cwd, folder), 'dir');
        }
        const expected = original(driver, cwd);
        db = temporaryDatabase(env);
        const socket = createServer();
        const port = await listen(socket);
        await socket[Symbol.asyncDispose]();
        const origin = 'http://' + host + ':' + port;
        const service = {
            ...env,
            MARKET_DISABLE_DIR: config.MARKET_DISABLE_DIR ?? mkdtempSync(join(cwd, 'ledger-')),
            ...config,
            APP_ENV: 'testing',
            APP_URL: config.APP_URL ?? origin,
            APP_KEY: 'base64:' + randomBytes(32).toString('base64'),
            DATABASE_URL: db.url,
            MARKET_STORAGE: join(cwd, 'storage'),
            MARKET_TRACE: 'true',
        };
        run(binary, ['migrate'], { cwd, env: service });
        run(binary, ['marketplace:import', archive, '--activate'], { cwd, env: service });
        server = spawn(binary, ['serve', '--host', host, '--port', String(port)], {
            cwd,
            env: service,
            stdio: ['ignore', 'ignore', 'pipe'],
        });
        const requests = [];
        createInterface({ input: server.stderr }).on('line', (line) => {
            if (line.startsWith('MARKET_GET ')) requests.push(JSON.parse(line.slice('MARKET_GET '.length)));
        });
        await once(server, 'spawn');
        for (let i = 0; i < 100; i++) {
            assert.equal(server.exitCode, null, '市场服务提前退出');
            const up = await fetch(origin + '/up', { redirect: 'error', signal: AbortSignal.timeout(500) }).catch(
                () => null,
            );
            if (up?.ok) {
                await up.body.cancel();
                return await check({
                    binary,
                    service,
                    driver,
                    cwd,
                    env,
                    origin,
                    requests,
                    expected,
                    target: join(cwd, 'market-admin'),
                });
            }
            await delay(50);
        }
        assert.fail('回环市场服务未就绪');
    } finally {
        try {
            if (server?.exitCode === null && server.signalCode === null && server.kill()) {
                const timeout = setTimeout(() => server.kill('SIGKILL'), 3000);
                await once(server, 'close');
                clearTimeout(timeout);
            }
            db?.drop();
        } finally {
            rmSync(cwd, { recursive: true, force: true });
        }
    }
}

async function init({ driver, cwd, env, requests, origin }, plugin = 'dict') {
    const args = [
        'init',
        'market-admin',
        '--plugins',
        plugin,
        '--marketplace-url',
        origin + '/marketplace/index.html',
        '--db-driver',
        driver,
        '--admin-user',
        'owner-' + secret().slice(0, 8),
        '--admin-password-stdin',
    ];
    const passwords = [secret()];
    if (driver === 'mysql') {
        args.push('--db-password-stdin');
        passwords.unshift(secret());
    }
    const client = {
        ...env,
        CARGO_HOME: cwd,
        CARGO_NET_OFFLINE: process.env.CARGO_NET_OFFLINE,
        RUSTUP_HOME: process.env.RUSTUP_HOME ?? join(homedir(), '.rustup'),
    };
    const start = requests.length;
    const result = await new Promise((done) => {
        const child = execFile(
            cli,
            args,
            { cwd, env: client, timeout: 240_000, killSignal: 'SIGKILL' },
            (error, stdout, stderr) => {
                done({ code: error ? (error.code ?? error.signal) : 0, output: stdout + stderr });
            },
        );
        child.stdin.end(passwords.join('\n') + '\n');
    });
    assert.ok(!passwords.some((value) => result.output.includes(value)), '客户端输出含凭据');
    return { ...result, requests: requests.slice(start) };
}

async function verifyProject(t, market) {
    const { driver, expected, target } = market;
    const result = await init(market);
    assert.ok(!result.output.includes('Cargo 无法生成锁文件'), '请检查 Cargo 工具链、缓存和网络');
    assert.equal(result.code, 0, '原版 CLI 创建项目失败');
    assert.deepEqual(result.requests, expected.requests, '必须从真实市场获取目录和指定驱动包');
    t.diagnostic('直连 GET ' + JSON.stringify(result.requests));
    assert.ok(result.output.includes('正在获取插件 dict v2.0.0 (' + driver + ')'), '客户端未采用远端插件');
    const marker = JSON.parse(readFileSync(join(target, 'pear-project.json')));
    assert.equal(marker.driver ?? 'postgres', driver);
    assert.ok(readFileSync(join(target, 'Cargo.toml'), 'utf8').includes('"database-' + driver + '"'));
    const plugins = join(target, 'plugins');
    assert.ok(!existsSync(join(plugins, 'marketplace')));
    assert.deepEqual(
        readdirSync(plugins, { withFileTypes: true })
            .filter((entry) => entry.isDirectory())
            .map((entry) => entry.name),
        ['dict'],
    );
    assert.deepEqual(JSON.parse(readFileSync(join(plugins, 'enabled.json'))), ['dict']);
    for (const [path, bytes] of expected.files) {
        assert.deepEqual(readFileSync(join(plugins, 'dict', path)), bytes, path);
    }
}

export {
    archive,
    catalogPath,
    cli,
    drivers,
    host,
    init,
    listen,
    original,
    run,
    secret,
    sha256,
    temporaryDatabase,
    verifyProject,
    withMarket,
};
