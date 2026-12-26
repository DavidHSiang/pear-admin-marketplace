import { createHash } from 'node:crypto';
import { constants, closeSync, fstatSync, lstatSync, openSync, readFileSync, realpathSync } from 'node:fs';
import { basename, join, isAbsolute } from 'node:path';

const prefix = '/marketplace/';
const index = prefix + 'index.html';
const catalog = prefix + 'catalog.json';
const MiB = 1024 * 1024;
const types = {
    css: 'text/css; charset=utf-8',
    js: 'text/javascript; charset=utf-8',
    woff2: 'font/woff2',
    woff: 'font/woff',
    png: 'image/png',
    svg: 'image/svg+xml',
};
const databases = ['postgres', 'mysql', 'sqlite'];
const hash = (data) => createHash('sha256').update(data).digest('hex');

function validParent(value) {
    if (typeof value !== 'string' || !URL.canParse(value)) return false;
    const url = new URL(value);
    const host = url.hostname;
    if (url.origin !== value || url.port === '0') return false;
    if (
        !host.startsWith('[') &&
        !host.split('.').every((label) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label))
    )
        return false;
    return (
        url.protocol === 'https:' ||
        (url.protocol === 'http:' && !!url.port && ['localhost', '127.0.0.1', '[::1]'].includes(host))
    );
}

function locked(query) {
    const params = new URLSearchParams(query);
    const embeds = params.getAll('embed');
    const drivers = params.getAll('db');
    return embeds.length === 1 && embeds[0] === '1' && drivers.length === 1 && databases.includes(drivers[0]);
}

function requirePublic(valid) {
    if (!valid) throw new Error('静态副本包含无效的公开文件。');
}

function read(root, path, limit) {
    const file = join(root, path);
    requirePublic(realpathSync(file) === file);
    const fd = openSync(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    try {
        const info = fstatSync(fd);
        requirePublic(info.isFile() && info.nlink === 1 && info.size > 0 && info.size <= limit);
        return readFileSync(fd);
    } finally {
        closeSync(fd);
    }
}

// Only Vite assets referenced by the public entry and ZIPs named by this catalog may be served.
function inventory(root) {
    const files = new Map();
    function add(path, type, maxSize) {
        const data = read(root, path, maxSize);
        files.set(path, { type, size: data.length, sha256: hash(data) });
        return data;
    }
    const html = add(index, 'text/html; charset=utf-8', MiB).toString();
    for (const [, path, ext] of html.matchAll(
        /(?:src|href)="(\/marketplace\/assets\/[\w-][\w.-]*\.(js|css|woff2?|png|svg))"/g,
    )) {
        add(path, types[ext], 8 * MiB);
    }
    const data = JSON.parse(add(catalog, 'application/json; charset=utf-8', MiB));
    requirePublic(data.format === 1 && Array.isArray(data.plugins) && data.plugins.length <= 256);
    function register(entry, driver) {
        const { file, size, sha256 } = entry;
        const path = prefix + file;
        requirePublic(typeof file === 'string' && file.length <= 1024 && !files.has(path));
        if (driver !== undefined) {
            requirePublic(
                databases.includes(driver) &&
                    /^packages\/(postgres|mysql|sqlite)\/[\w+][\w.+-]*\.zip$/.test(file) &&
                    file.startsWith('packages/' + driver + '/'),
            );
        } else {
            requirePublic(file === 'packages/marketplace-1.0.0.zip');
        }
        requirePublic(Number.isSafeInteger(size) && size > 0 && size <= 64 * MiB && /^[a-f0-9]{64}$/.test(sha256));
        files.set(path, { type: 'application/zip', size, sha256 });
    }
    for (const plugin of data.plugins)
        for (const [driver, entry] of Object.entries(plugin.downloads)) register(entry, driver);
    if (data.connector) register(data.connector);
    return files;
}

export function staticSite(root, allowedParents = []) {
    requirePublic(isAbsolute(root) && lstatSync(root).isDirectory());
    const base = realpathSync(root);
    const files = inventory(base);
    const parents = Array.isArray(allowedParents) && allowedParents.every(validParent) ? allowedParents.join(' ') : '';
    return (req, res) => {
        res.setHeader('Cache-Control', 'no-store');
        res.setHeader('X-Content-Type-Options', 'nosniff');
        res.setHeader('Referrer-Policy', 'no-referrer');
        res.setHeader('X-Frame-Options', 'DENY');
        res.setHeader('Content-Security-Policy', "default-src 'none'; frame-ancestors 'none'");
        if (!['GET', 'HEAD'].includes(req.method)) {
            res.writeHead(405, { Allow: 'GET, HEAD' }).end();
            return;
        }
        const url = req.url;
        const boundary = url.indexOf('?');
        const path = boundary < 0 ? url : url.slice(0, boundary);
        const entry = files.get(path);
        if (!entry || (boundary >= 0 && path !== index)) {
            res.writeHead(404).end();
            return;
        }
        let bytes;
        try {
            bytes = read(base, path, entry.size);
            requirePublic(bytes.length === entry.size && hash(bytes) === entry.sha256);
        } catch {
            res.writeHead(503).end();
            return;
        }
        if (path === index) {
            const allow = parents && boundary >= 0 && locked(url.slice(boundary + 1));
            if (allow) res.removeHeader('X-Frame-Options');
            res.setHeader(
                'Content-Security-Policy',
                "default-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors " +
                    (allow ? parents : "'none'"),
            );
        }
        if (entry.type === 'application/zip')
            res.setHeader('Content-Disposition', 'attachment; filename="' + basename(path) + '"');
        res.writeHead(200, { 'Content-Type': entry.type, 'Content-Length': bytes.length });
        res.end(req.method === 'HEAD' ? undefined : bytes);
    };
}
