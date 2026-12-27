export const drivers = { postgres: 'PostgreSQL', mysql: 'MySQL', sqlite: 'SQLite' } as const;
export const categories = { business: '业务功能', extension: '扩展工具', example: '开发示例' } as const;
export type Category = keyof typeof categories;
export type Driver = keyof typeof drivers;
export type Package = { file: string; size: number; sha256: string };
export type Plugin = {
    id: string;
    name: string;
    version: string;
    category: Category;
    description: string;
    required: string[];
    optional: string[];
    default_enabled: boolean;
    downloads: Partial<Record<Driver, Package>>;
};
export type Catalog = { format: 1; plugins: Plugin[]; connector?: Package & Pick<Plugin, 'name' | 'id' | 'version'> };
export type Filters = { q: string; category: Category | ''; db: Driver | '' };

export type Offer = Pick<Plugin, 'name' | 'version' | 'description' | 'category'> & {
    plugin_key: string;
    drivers: Driver[];
    price_cents: number;
};
export type Listing = Plugin | (Offer & { id: string });

export function filterPlugins(free: Plugin[], { q, category, db }: Filters, offers: Offer[] = []) {
    const plugins: Listing[] = [...free, ...offers.map((offer) => ({ ...offer, id: offer.plugin_key }))];
    const search = q.trim().toLowerCase();
    return plugins.filter(
        (plugin) =>
            (!category || plugin.category === category) &&
            (!db || ('downloads' in plugin ? plugin.downloads[db] : plugin.drivers.includes(db))) &&
            (!search ||
                [plugin.name, plugin.id, plugin.description].some((value) => value.toLowerCase().includes(search))),
    );
}

export function isCategory(value: string): value is Category {
    return typeof value === 'string' && Object.hasOwn(categories, value);
}

export function formatSize(size: number) {
    if (size < 1024) return size + ' B';
    return size < 1024 * 1024 ? (size / 1024).toFixed(1) + ' KiB' : (size / 1024 / 1024).toFixed(1) + ' MiB';
}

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

function validId(id: unknown) {
    return typeof id === 'string' && /^[a-z][\w-]{0,63}$/i.test(id);
}

function validLabel(value: unknown) {
    return typeof value === 'string' && value.trim().length > 0 && !/[\p{Cc}\u2028\u2029]/u.test(value);
}

export function parseCatalog(payload: unknown): Catalog {
    const catalog = payload as Catalog;
    ensure(catalog.format === 1 && Array.isArray(catalog.plugins) && catalog.plugins.length <= 256);
    const ids = new Set<string>();
    const files = new Set<string>();
    for (const plugin of catalog.plugins) {
        ensure(validId(plugin.id) && plugin.id.toLowerCase() !== 'marketplace' && !ids.has(plugin.id));
        ids.add(plugin.id);
        ensure(validLabel(plugin.name) && validLabel(plugin.version) && isCategory(plugin.category));
        ensure(typeof plugin.description === 'string' && typeof plugin.default_enabled === 'boolean');
        ensure(Array.isArray(plugin.required) && Array.isArray(plugin.optional));
        const deps = [...plugin.required, ...plugin.optional];
        ensure(deps.every(validId) && deps.length === new Set(deps).size);
        ensure(Object.keys(plugin.downloads).length > 0);
        for (const [db, item] of Object.entries(plugin.downloads)) {
            ensure(isDriver(db));
            validatePackage(item, 'packages/' + db + '/');
            ensure(!files.has(item.file));
            files.add(item.file);
        }
    }
    if (catalog.connector !== undefined) {
        const connector = catalog.connector;
        ensure(connector.id === 'marketplace' && validLabel(connector.name) && validLabel(connector.version));
        ensure(connector.file === 'packages/marketplace-1.0.0.zip');
        validatePackage(connector, 'packages/');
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

export function dependencyOrder(plugin: Plugin, plugins: Map<string, Plugin>, db: Driver | '') {
    const required = new Set<Plugin>();
    const pending = new Set<Plugin>();
    const visited = new Set<Plugin>();
    const order: Plugin[] = [];
    let issue = '';

    function include(item: Plugin) {
        if (required.has(item)) return;
        required.add(item);
        for (const id of item.required) {
            const dep = plugins.get(id);
            if (!dep || (db && !dep.downloads[db])) {
                issue ||= '暂缺必需依赖「' + (dep?.name ?? id) + '」';
            } else include(dep);
        }
    }

    function visit(item: Plugin) {
        if (visited.has(item) || issue) return;
        if (pending.has(item)) {
            issue = '检测到循环依赖，请联系插件作者';
            return;
        }
        pending.add(item);
        for (const id of [...item.required, ...item.optional]) {
            const dep = plugins.get(id);
            if (dep && (!db || dep.downloads[db])) visit(dep);
        }
        pending.delete(item);
        visited.add(item);
        if (required.has(item)) order.push(item);
    }

    include(plugin);
    visit(plugin);
    return { order, issue };
}

export function packageFor(plugin: Plugin, db: Driver | '', plugins: Map<string, Plugin>) {
    const item = db ? plugin.downloads[db] : undefined;
    const dependencies = dependencyOrder(plugin, plugins, db);
    const issue = db && !item ? '此版本没有 ' + drivers[db] + ' 安装包' : dependencies.issue;
    return { download: issue ? undefined : item, issue, order: dependencies.order };
}
