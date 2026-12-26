export const drivers = { postgres: 'PostgreSQL', mysql: 'MySQL', sqlite: 'SQLite' } as const;
export type Driver = keyof typeof drivers;
export type Package = { file: string; size: number; sha256: string };
export type Plugin = {
    id: string;
    name: string;
    version: string;
    downloads: Partial<Record<Driver, Package>>;
};
export type Catalog = { format: 1; plugins: Plugin[] };

function ensure(valid: unknown): asserts valid {
    if (!valid) throw new Error('插件目录格式无效');
}

export function isDriver(value: string): value is Driver {
    return Object.hasOwn(drivers, value);
}

function validatePackage(item: Package, prefix: string) {
    ensure(typeof item.file === 'string' && item.file.startsWith(prefix) && item.file.length <= 1024);
    ensure(/^[A-Za-z0-9_+][\w.+-]*\.zip$/.test(item.file.slice(prefix.length)));
    ensure(Number.isSafeInteger(item.size) && item.size > 0 && item.size <= 64 * 1024 * 1024);
    ensure(typeof item.sha256 === 'string' && /^[a-f0-9]{64}$/i.test(item.sha256));
}

export function parseCatalog(payload: unknown): Catalog {
    const catalog = payload as Catalog;
    ensure(catalog.format === 1 && Array.isArray(catalog.plugins) && catalog.plugins.length <= 256);
    const ids = new Set<string>();
    for (const plugin of catalog.plugins) {
        ensure(typeof plugin.id === 'string' && /^[a-z][\w-]{0,63}$/i.test(plugin.id) && !ids.has(plugin.id));
        ids.add(plugin.id);
        ensure(typeof plugin.name === 'string' && typeof plugin.version === 'string');
        ensure(Object.keys(plugin.downloads).length > 0);
        for (const [db, item] of Object.entries(plugin.downloads)) {
            ensure(isDriver(db));
            validatePackage(item, 'packages/' + db + '/');
        }
    }
    return catalog;
}

export async function loadCatalog(url: string, signal: AbortSignal) {
    ensure(url === '/marketplace/catalog.json');
    const response = await fetch(url, {
        credentials: 'omit',
        redirect: 'error',
        cache: 'no-store',
        signal: AbortSignal.any([signal, AbortSignal.timeout(12_000)]),
    });
    ensure(response.status === 200 && response.body);
    const reader = response.body.getReader();
    const decoder = new TextDecoder('utf-8', { fatal: true });
    let size = 0;
    let text = '';
    try {
        for (;;) {
            const chunk = await reader.read();
            if (chunk.done) break;
            size += chunk.value.byteLength;
            ensure(size <= 1024 * 1024);
            text += decoder.decode(chunk.value, { stream: true });
        }
        return parseCatalog(JSON.parse(text + decoder.decode()));
    } finally {
        await reader.cancel();
    }
}

export function packageFor(plugin: Plugin, db: Driver | '') {
    return db ? plugin.downloads[db] : undefined;
}
