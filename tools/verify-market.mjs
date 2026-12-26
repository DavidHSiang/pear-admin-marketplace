import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, statSync } from 'node:fs';
import { get } from 'node:https';
import { resolve } from 'node:path';

const archiveHash = '1675ddfb5a853b14b1338b99d22ad28828255b395fbd825103febe9c0ecf7409';
const catalogHash = '8f78a0d9ec135faf2f4cb2e916586f74baacabc1c2392cb55026641f1b162979';
const catalogPath = '/marketplace/catalog.json';
const cap = 1024 * 1024;
const sha256 = (body) => createHash('sha256').update(body).digest('hex');

class VerificationError extends Error {}

function check(condition, message) {
    if (!condition) throw new VerificationError(message);
}

function readLocal(path, maxSize, label) {
    check(typeof path === 'string' && path.length > 0, '请指定' + label + '路径。');
    try {
        const file = statSync(path);
        if (file.isFile() && file.size > 0 && file.size <= maxSize) return readFileSync(path);
    } catch {
        // A filesystem exception can contain a private path.
    }
    throw new VerificationError(label + '不可读或大小不正确。');
}

function baseline(archive) {
    const bytes = readLocal(archive, 64 * cap, '正式归档');
    check(sha256(bytes) === archiveHash, '正式归档 SHA-256 与 v2.2.0 不符。');
    const files = [];
    function extract(file, size, hash) {
        const result = spawnSync('unzip', ['-p', resolve(archive), file], {
            maxBuffer: size,
            timeout: 30000,
            env: { PATH: process.env.PATH },
        });
        check(
            result.status === 0 && result.stdout.length === size && sha256(result.stdout) === hash,
            '正式归档内 ' + file + ' 解压或校验失败。',
        );
        files.push({ path: '/marketplace/' + file, size, sha256: hash });
        return result.stdout;
    }
    const catalog = JSON.parse(extract('catalog.json', 9298, catalogHash));
    const packages = [...catalog.plugins.flatMap((plugin) => Object.values(plugin.downloads)), catalog.connector];
    check(catalog.plugins.length === 10 && packages.length === 31, '正式归档内的插件或包数量异常。');
    for (const entry of packages) extract(entry.file, entry.size, entry.sha256);
    return { catalog, files };
}

function endpoint(origin, ca, timeout) {
    const match =
        typeof origin === 'string' && /^https:\/\/(127\.0\.0\.1|localhost|\[::1\])(?::([1-9]\d{0,4}))?$/.exec(origin);
    check(
        match && match[0] === origin && Number(match[2] ?? 443) <= 65535,
        '候选源必须是无路径的本机回环 HTTPS 地址。',
    );
    check(Buffer.isBuffer(ca) && ca.length > 0 && ca.length <= cap, '需要 PEM 格式的测试 CA 证书。');
    check(Number.isInteger(timeout) && timeout >= 1 && timeout <= 30000, '超时必须为 1 到 30000 毫秒。');
    return {
        hostname: match[1] === '[::1]' ? '::1' : '127.0.0.1',
        port: Number(match[2] ?? 443),
        servername: match[1] === 'localhost' ? 'localhost' : undefined,
        headers: { Host: origin.slice('https://'.length), 'Accept-Encoding': 'identity' },
        ca,
        rejectUnauthorized: true,
        agent: false,
    };
}

// Descend only through trusted keys. Neither response text nor arbitrary keys belong in diagnostics.
function difference(expected, actual, field = 'catalog') {
    if (expected === actual) return null;
    if (
        !expected ||
        !actual ||
        typeof expected !== 'object' ||
        typeof actual !== 'object' ||
        Array.isArray(expected) !== Array.isArray(actual)
    )
        return field;
    for (const [key, value] of Object.entries(expected)) {
        const next = field + (Array.isArray(expected) ? '[' + key + ']' : '.' + key);
        if (!Object.hasOwn(actual, key)) return next;
        const changed = difference(value, actual[key], next);
        if (changed) return changed;
    }
    return Object.keys(expected).length === Object.keys(actual).length ? null : field;
}

function verifyCatalog(data, expected) {
    let actual;
    try {
        actual = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(data));
    } catch {
        throw new VerificationError(catalogPath + ' 不是有效的 UTF-8 JSON。');
    }
    const changed = difference(expected, actual);
    check(!changed, catalogPath + ' 字段不一致 · ' + changed);
}

async function inspect(response, file, catalog) {
    const { path, size } = file;
    const json = path === catalogPath;
    const { headers, statusCode } = response;
    check(statusCode === 200, path + ' 应直返 HTTP 200，收到 ' + statusCode + '。');
    const type = headers['content-type'] ?? '';
    check(
        json
            ? /^application\/json(?:\s*;\s*charset\s*=\s*(?:utf-8|"utf-8"))?$/i.test(type)
            : /^application\/zip$/i.test(type),
        path + ' Content-Type 不符。',
    );
    check(
        headers['cache-control']?.split(',').some((part) => part.trim().toLowerCase() === 'no-store'),
        path + ' Cache-Control 缺少 no-store。',
    );
    const declared = Number(headers['content-length']);
    check(
        Number.isSafeInteger(declared) && declared > 0 && (json ? declared <= cap : declared === size),
        path + ' Content-Length 不符。',
    );
    const hash = createHash('sha256');
    const chunks = [];
    let received = 0;
    for await (const chunk of response) {
        received += chunk.length;
        check(received <= declared, path + ' 响应长度超限。');
        hash.update(chunk);
        if (json) chunks.push(chunk);
    }
    if (json) verifyCatalog(Buffer.concat(chunks), catalog);
    check(response.complete && received === size && received === declared, path + ' 响应长度不符。');
    check(hash.digest('hex') === file.sha256, path + ' SHA-256 不符。');
}

async function verifyFile(options, file, catalog, timeout) {
    const { path } = file;
    const controller = new AbortController();
    const expire = () => controller.abort();
    const connect = setTimeout(expire, Math.min(timeout, 5000));
    const total = setTimeout(expire, timeout);
    let request;
    try {
        const response = await new Promise((resolve, reject) => {
            request = get({ ...options, path, signal: controller.signal }, resolve);
            request.once('socket', (socket) => socket.once('secureConnect', () => clearTimeout(connect)));
            request.on('error', reject);
        });
        await inspect(response, file, catalog);
    } catch (error) {
        if (error instanceof VerificationError) throw error;
        if (controller.signal.aborted) throw new VerificationError(path + ' 连接或读取超时。');
        throw new VerificationError(path + ' TLS 证书、连接或响应异常。');
    } finally {
        clearTimeout(connect);
        clearTimeout(total);
        request?.destroy();
    }
}

export async function verifyMarket({ origin, archive, ca, timeout = 30000 } = {}) {
    const options = endpoint(origin, ca, timeout);
    const { catalog, files } = baseline(archive);
    // Fetch only names from the pinned archive, never URLs supplied by the candidate.
    for (const file of files) await verifyFile(options, file, catalog, timeout);
    return { plugins: catalog.plugins.length, packages: files.length - 1, catalog_sha256: catalogHash, files };
}

if (import.meta.main) {
    try {
        const report = await verifyMarket({
            origin: process.env.PEAR_CANDIDATE_ORIGIN,
            archive: process.env.PEAR_MARKET_ARCHIVE,
            ca: readLocal(process.env.PEAR_CANDIDATE_CA, cap, '测试 CA 证书'),
        });
        process.stdout.write(JSON.stringify(report, null, 2) + '\n');
    } catch (error) {
        console.error(error instanceof VerificationError ? error.message : '核验失败，请检查本机候选源和正式归档。');
        process.exitCode = 1;
    }
}
