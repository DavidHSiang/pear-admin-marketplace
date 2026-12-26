import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
    chmodSync,
    closeSync,
    copyFileSync,
    lstatSync,
    mkdirSync,
    mkdtempSync,
    openSync,
    readdirSync,
    readFileSync,
    readSync,
    realpathSync,
    renameSync,
    rmSync,
    writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { basename, dirname, isAbsolute, join, resolve, sep } from 'node:path';
import { parseArgs, isDeepStrictEqual } from 'node:util';

const project = resolve(import.meta.dirname, '..');
class Stop extends Error {}
function requireThat(value, message) {
    if (!value) throw new Stop(message);
}

function fileDigest(path) {
    const digest = createHash('sha256');
    const input = openSync(path, 'r');
    const chunk = Buffer.alloc(65536);
    try {
        let bytes;
        while ((bytes = readSync(input, chunk)) > 0) digest.update(chunk.subarray(0, bytes));
        return digest.digest('hex');
    } finally {
        closeSync(input);
    }
}

// Resolve the longest existing prefix so a not-yet-created public disk and aliases receive the same protection.
function prospective(path) {
    if (lstatSync(path, { throwIfNoEntry: false })) return realpathSync(path);
    return join(prospective(dirname(path)), basename(path));
}

function checkPrivate(...paths) {
    const publicRoots = [project, process.cwd()]
        .flatMap((root) => [join(root, 'public'), join(root, 'storage/app/public')])
        .flatMap((p) => [p, prospective(p)])
        .map((p) => p.toLowerCase() + sep);
    for (const path of paths) {
        if (!path) continue;
        requireThat(isAbsolute(path), '请使用绝对路径。');
        const versions = [resolve(path), prospective(resolve(path))];
        requireThat(
            versions.every((candidate) =>
                publicRoots.every((root) => !(candidate.toLowerCase() + sep).startsWith(root)),
            ),
            '备份、私有卷和禁用记录不可使用公开目录或其别名。',
        );
    }
}

function folder(path) {
    requireThat(
        path && isAbsolute(path) && lstatSync(path).isDirectory(),
        '需要现有的独立绝对目录，不能使用符号链接。',
    );
    return realpathSync(path);
}

function fresh(path) {
    requireThat(
        path && isAbsolute(path) && !lstatSync(path, { throwIfNoEntry: false }),
        '目标目录必须是全新绝对路径。',
    );
    return join(folder(dirname(path)), basename(path));
}

function separate(...paths) {
    const roots = paths.map((p) => p.toLowerCase() + sep);
    requireThat(
        roots.every((root, i) => roots.every((other, j) => i === j || !root.startsWith(other))),
        '私有卷、公开目录、备份及禁用记录必须相互独立。',
    );
}

function files(root) {
    const entries = [];
    function walk(dir) {
        for (const name of readdirSync(join(root, dir)).sort()) {
            const key = join(dir, name);
            const path = join(root, key);
            const stat = lstatSync(path);
            if (stat.isDirectory()) {
                entries.push([key, null]);
                walk(key);
            } else {
                requireThat(stat.isFile(), '拒绝备份或导出符号链接和特殊文件。');
                entries.push([key, fileDigest(path)]);
            }
        }
    }
    walk('');
    return entries;
}

function copy(source, target) {
    const before = files(source);
    mkdirSync(target, { mode: 0o700 });
    for (const [key, hash] of before) {
        if (hash === null) mkdirSync(join(target, key), { mode: 0o700 });
        else {
            copyFileSync(join(source, key), join(target, key));
            chmodSync(join(target, key), 0o600);
        }
    }
    requireThat(isDeepStrictEqual(before, files(target)), '复制期间文件发生变化。');
}

function journal(root) {
    requireThat(lstatSync(root).isDirectory(), '禁用记录目录无效。');
    const entries = files(root);
    const head = JSON.parse(readFileSync(join(root, 'head.json'), 'utf8'));
    requireThat(
        Number.isSafeInteger(head.sequence) && head.sequence >= 0 && entries.length === head.sequence + 1,
        '禁用记录与水位数量不符。',
    );
    for (let i = 0; i < head.sequence; i++) {
        requireThat(entries[i][0] === 'event-' + String(i + 1).padStart(20, '0') + '.json', '禁用记录断序。');
    }
    return { sequence: head.sequence, digest: createHash('sha256').update(JSON.stringify(entries)).digest('hex') };
}

function publish(destination, build) {
    const stage = mkdtempSync(join(dirname(destination), '.market-stage-'));
    try {
        const result = build(stage);
        fresh(destination);
        renameSync(stage, destination);
        return result;
    } catch (error) {
        rmSync(stage, { recursive: true, force: true });
        throw error;
    }
}

function seal(stage, body) {
    const path = join(stage, 'manifest.json');
    writeFileSync(path, JSON.stringify(body), { mode: 0o600, flag: 'wx' });
    return { manifestSha256: fileDigest(path), ...body.state };
}

function unseal(root, digest, kind) {
    const path = join(root, 'manifest.json');
    requireThat(lstatSync(path).isFile() && fileDigest(path) === digest, '清单与独立存放的摘要不符。');
    const parsed = JSON.parse(readFileSync(path, 'utf8'));
    requireThat(parsed.kind === kind, '清单用途错误。');
    return parsed;
}

function run(file, args, env, label, cwd = process.cwd()) {
    const result = spawnSync(file, args, { env, cwd, timeout: 3600000, encoding: 'utf8' });
    requireThat(result.status === 0, label + '失败，保持停止分发并核对输入。');
    return result.stdout.trim();
}

function app(args, env = process.env) {
    const file = env.MARKET_BINARY;
    requireThat(file && isAbsolute(file), '请指定 MARKET_BINARY 的绝对路径。');
    const database = env.DATABASE_URL;
    requireThat(database && !database.includes(','), '须明确指定单个 PostgreSQL 连接，连接串内的逗号请转义。');
    const single = {
        ...env,
        DB_CONNECTION: 'postgres',
        DB_WRITE_URL: database,
        DB_READ_URL: database,
        DB_READ_HOSTS: database,
    };
    return JSON.parse(run(file, ['marketplace:recovery', ...args], single, '快照和禁用核验'));
}

function postgres(action) {
    const db = new URL(process.env.DATABASE_URL);
    const name = db.pathname.slice(1);
    requireThat(
        ['postgres:', 'postgresql:'].includes(db.protocol) &&
            /^[a-z_][\w-]*$/i.test(name) &&
            db.hostname &&
            db.username &&
            !db.hash &&
            [...db.searchParams.keys()].every((key) =>
                ['sslmode', 'sslrootcert', 'sslcert', 'sslkey', 'application_name'].includes(key),
            ),
        '数据库 URL 须指定独立 PostgreSQL 实例、用户和数据库名。',
    );
    const env = {
        PATH: process.env.PATH,
        PGHOST: db.hostname.replace(/^\[|\]$/g, ''),
        PGPORT: db.port || '5432',
        PGUSER: decodeURIComponent(db.username),
        PGPASSWORD: decodeURIComponent(db.password),
        PGDATABASE: name,
        PGCONNECT_TIMEOUT: '8',
    };
    for (const key of ['sslmode', 'sslrootcert', 'sslcert', 'sslkey']) {
        if (db.searchParams.has(key)) env['PG' + key.toUpperCase()] = db.searchParams.get(key);
    }
    const version = Number(run('psql', ['-X', '-Atw', '-c', 'SHOW server_version_num'], env, '数据库版本核对'));
    const major = Math.floor(version / 10000);
    const binary = run(action, ['--version'], env, '客户端版本核对');
    requireThat(major > 0 && binary.includes(' ' + major + '.'), '请使用与数据库主版本一致的 PostgreSQL 工具。');
    return { db, env, major };
}

function save(output, journalDir, storage, ledger) {
    const state = app(['--check']);
    const anchor = journal(ledger);
    const { env, major } = postgres('pg_dump');
    const result = publish(output, (stage) => {
        const dump = join(stage, 'database.dump');
        run('pg_dump', ['-w', '-Fc', '--no-owner', '--no-acl', '--file', dump], env, 'pg_dump');
        copy(storage, join(stage, 'private'));
        requireThat(
            isDeepStrictEqual(state, app(['--check'])) && isDeepStrictEqual(anchor, journal(ledger)),
            '备份期间目录或禁用记录变化。',
        );
        return seal(stage, { kind: 'market-backup-v1', state, major, anchor, files: files(stage) });
    });
    publish(journalDir, (stage) => copyJournal(stage, ledger, anchor));
    return { ...result, journalSha256: anchor.digest };
}

function copyJournal(stage, ledger, anchor) {
    copy(ledger, join(stage, 'decisions'));
    requireThat(isDeepStrictEqual(anchor, journal(join(stage, 'decisions'))), '独立禁用记录复制失败。');
    return { sequence: anchor.sequence, journalSha256: anchor.digest };
}

function restore(options, storage, ledger) {
    const input = folder(options.input);
    const recent = folder(options.journal);
    const name = options.database;
    separate(storage, ledger, input, recent, realpathSync(join(project, 'public')));
    requireThat(
        /^pear_market_restore_[a-z0-9_]{1,42}$/.test(name) && options.actor?.trim() && options.reason?.trim(),
        '须提供全新隔离库名、操作者和恢复原因。',
    );
    const backup = unseal(input, options.digest, 'market-backup-v1');
    const actual = files(input).filter(([file]) => file !== 'manifest.json');
    requireThat(isDeepStrictEqual(backup.files, actual), '备份不完整或摘要不符。');
    const anchor = journal(ledger);
    requireThat(
        anchor.sequence >= backup.anchor.sequence &&
            anchor.digest === options['journal-digest'] &&
            isDeepStrictEqual(anchor, journal(folder(join(recent, 'decisions')))),
        '最新禁用清单缺失、过旧或与可信水位不一致。',
    );
    const { db, env, major } = postgres('pg_restore');
    requireThat(major === backup.major, '还原端须使用与备份相同主版本的 PostgreSQL。');
    run('createdb', ['-w', '--maintenance-db', env.PGDATABASE, '--template=template0', name], env, '创建全新隔离库');
    run(
        'pg_restore',
        [
            '-w',
            '--exit-on-error',
            '--single-transaction',
            '--no-owner',
            '--no-acl',
            '--dbname',
            name,
            join(input, 'database.dump'),
        ],
        env,
        'pg_restore',
    );
    copy(join(input, 'private'), storage);
    db.pathname = '/' + name;
    const service = { ...process.env, DATABASE_URL: db.href, MARKET_STORAGE: storage };
    const restored = app(['--restore-database', name, '--actor', options.actor, '--reason', options.reason], service);
    requireThat(
        isDeepStrictEqual(restored, app(['--check'], service)) && isDeepStrictEqual(anchor, journal(ledger)),
        '还原后核对失败或禁用记录已变化。',
    );
    return restored;
}

function exportSite(output, ledger) {
    return publish(output, (stage) => {
        const site = join(stage, 'site');
        const market = join(site, 'marketplace');
        const web = join(stage, 'public-build');
        const anchor = journal(ledger);
        run(
            'npm',
            ['run', 'build:static', '--', '--outDir', web],
            { PATH: process.env.PATH, HOME: process.env.HOME },
            '静态公开页构建',
            project,
        );
        const assets = files(web);
        requireThat(
            assets.some(([path]) => path === 'index.html') &&
                assets.every(([path, hash]) =>
                    hash === null
                        ? path === 'assets'
                        : path === 'index.html' || /^assets\/[\w.-]+\.(js|css|woff2?|svg|png)$/.test(path),
                ),
            '构建结果含未许可的资源。',
        );
        mkdirSync(site, { mode: 0o700 });
        const state = app(['--export', market]);
        renameSync(join(web, 'index.html'), join(market, 'index.html'));
        renameSync(join(web, 'assets'), join(market, 'assets'));
        rmSync(web, { recursive: true });
        requireThat(
            state.catalog_sha256 === fileDigest(join(market, 'catalog.json')) &&
                isDeepStrictEqual(anchor, journal(ledger)),
            '静态副本生成期间禁用记录或目录有变化。',
        );
        return seal(stage, { kind: 'market-site-v1', state, anchor, files: files(site) });
    });
}

// The fallback can run without PostgreSQL. Keep its evidence and the live disable volume outside the HTTP root.
export async function fallback(input, digest, ledger, parents) {
    checkPrivate(input, ledger);
    const root = folder(input);
    const site = folder(join(root, 'site'));
    const source = folder(ledger);
    separate(root, source);
    const result = unseal(root, digest, 'market-site-v1');
    requireThat(
        isDeepStrictEqual(result.files, files(site)) && isDeepStrictEqual(result.anchor, journal(source)),
        '静态副本不完整或已失效。',
    );
    const { staticSite } = await import('./static.mjs');
    const serve = staticSite(site, parents);
    return (req, res) => {
        try {
            if (isDeepStrictEqual(result.anchor, journal(source))) return serve(req, res);
        } catch {
            /* No live evidence, no response body. */
        }
        res.writeHead(503, { 'cache-control': 'no-store' }).end();
    };
}

async function main() {
    process.umask(0o077);
    const text = { type: 'string' };
    const { positionals, values: opts } = parseArgs({
        allowPositionals: true,
        options: {
            input: text,
            output: text,
            journal: text,
            database: text,
            digest: text,
            'journal-digest': text,
            actor: text,
            reason: text,
            port: text,
            'writes-paused': { type: 'boolean' },
            parent: { type: 'string', multiple: true },
        },
    });
    const [mode] = positionals;
    requireThat(
        positionals.length === 1 && ['save', 'journal', 'restore', 'export', 'serve'].includes(mode),
        '请选择 save、journal、restore、export 或 serve。',
    );
    checkPrivate(process.env.MARKET_STORAGE, process.env.MARKET_DISABLE_DIR, opts.output, opts.input, opts.journal);
    const ledger = folder(process.env.MARKET_DISABLE_DIR);
    if (mode === 'serve') {
        const handler = await fallback(opts.input, opts.digest, ledger, opts.parent ?? []);
        const port = Number(opts.port);
        requireThat(Number.isInteger(port) && port >= 1024 && port <= 65535, '指定 1024 至 65535 的本机回环端口。');
        const server = createServer(handler);
        server.on('error', () => {
            console.error('启动静态回退站点失败。');
            process.exitCode = 1;
        });
        server.listen(port, '127.0.0.1', () => console.log('回环静态副本已启动。'));
        return;
    }
    requireThat(opts['writes-paused'], '停止写入并确认 --writes-paused 后再执行。');
    if (mode === 'restore') return restore(opts, fresh(process.env.MARKET_STORAGE), ledger);
    const storage = folder(process.env.MARKET_STORAGE);
    const output = fresh(opts.output);
    const roots = [storage, ledger, output, realpathSync(join(project, 'public'))];
    if (mode === 'save') {
        const recent = fresh(opts.journal);
        separate(...roots, recent);
        return save(output, recent, storage, ledger);
    }
    separate(...roots);
    if (mode === 'journal') {
        const anchor = journal(ledger);
        const state = app(['--check-journal']);
        requireThat(anchor.sequence === state.sequence, '禁用记录正在变化。');
        return publish(output, (stage) => copyJournal(stage, ledger, anchor));
    }
    return exportSite(output, ledger);
}

if (import.meta.main) {
    try {
        const summary = await main();
        if (summary) console.log(JSON.stringify(summary));
    } catch (error) {
        console.error(
            error instanceof Stop ? error.message : '执行中止。核对连接、独立目录及文件完整性，请勿开放流量。',
        );
        process.exitCode = 1;
    }
}
