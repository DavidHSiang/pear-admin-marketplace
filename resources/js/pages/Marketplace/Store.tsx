import { useEffect, useRef } from 'react';
import { Icon, PluginIcon } from '@/components/marketplace/Icons';
import { Database, StoreFrame } from '@/components/marketplace/StoreFrame';
import { categories, filterPlugins, formatSize, isCategory, type Listing, type Offer } from '@/marketplace/catalog';
import { price } from '@/marketplace/access';
import { useCatalog } from '@/marketplace/useCatalog';
import { useStoreFilters } from '@/marketplace/store';

const positions = new Map(
    ['monitor', 'photo', 'mail', 'dict', 'dept', 'log', 'giftManager', 'realip', 'replacePage', 'helloworld'].map(
        (id, i) => [id, i],
    ),
);
const rank = (plugin: Listing) => positions.get(plugin.id) ?? positions.size;

function remember(id: string, suffix: string) {
    try {
        sessionStorage.setItem('store.return', JSON.stringify({ id, suffix, top: window.scrollY }));
    } catch {
        // Browser privacy settings may leave only native scroll restoration available.
    }
}

function restore(suffix: string) {
    try {
        const record = sessionStorage.getItem('store.return');
        if (!record) return;
        sessionStorage.removeItem('store.return');
        const saved = JSON.parse(record) as { id: string; suffix: string; top: number };
        if (saved.suffix !== suffix || !Number.isFinite(saved.top)) return;
        const card = document.getElementById('plugin-' + saved.id);
        if (!card) return;
        window.scrollTo(0, saved.top);
        card.focus({ preventScroll: true });
    } catch {
        // Missing or invalid browser storage must not block the catalog.
    }
}

export default function Store({ catalogUrl, offers = [] }: { catalogUrl: string; offers?: Offer[] }) {
    const { catalog, failed, reload } = useCatalog(catalogUrl);
    const { q, db, category, suffix, update } = useStoreFilters();
    const search = useRef<HTMLInputElement>(null);
    const matches = filterPlugins(catalog?.plugins ?? [], { q, db, category: '' }, offers);
    const results = matches
        .filter((plugin) => !category || plugin.category === category)
        .sort((a, b) => rank(a) - rank(b));

    useEffect(() => {
        if (!catalog) return;
        const onReturn = () => restore(suffix);
        onReturn();
        window.addEventListener('pageshow', onReturn);
        return () => window.removeEventListener('pageshow', onReturn);
    }, [catalog, suffix]);

    function clear() {
        update({ q: '', category: '', db: '' });
        search.current?.focus();
    }

    return (
        <StoreFrame>
            <section className="store-hero" aria-label="查找插件">
                <svg className="contours" viewBox="0 0 680 215" preserveAspectRatio="none" aria-hidden="true">
                    {Array.from({ length: 15 }, (_, i) => (
                        <path
                            key={i}
                            d={`M${200 + i * 13} -30 C${290 + i * 12} 135 ${105 + i * 10} 120 ${36 + i * 10} 245 M${535 + i * 13} -30 C${480 + i * 13} 96 ${360 + i * 13} 150 ${505 + i * 13} 245`}
                        />
                    ))}
                </svg>
                <div className="wrap">
                    <div className="title-row">
                        <h1>插件市场</h1>
                        <a href="/store/themes">主题市场 →</a>
                        <a href="/docs/publish/">
                            插件开发指南 <span aria-hidden="true">↗</span>
                        </a>
                    </div>
                    <div className="store-controls">
                        <label>
                            <Icon name="search" />
                            <input
                                ref={search}
                                type="search"
                                name="q"
                                maxLength={100}
                                value={q}
                                aria-label="搜索插件名称、功能或 ID"
                                placeholder="搜索插件名称、功能或 ID"
                                onChange={(event) => update({ q: event.target.value })}
                            />
                        </label>
                        <Database db={db} update={update} />
                    </div>
                </div>
            </section>
            <div className="wrap store-results">
                <div role="group" aria-label="插件分类" className="store-categories">
                    {Object.entries({ '': '全部插件', ...categories }).map(([key, label]) => (
                        <button
                            key={key}
                            data-category={key}
                            aria-pressed={key === category}
                            onClick={() => update({ category: isCategory(key) ? key : '' })}
                        >
                            {label} {catalog && matches.filter((plugin) => !key || plugin.category === key).length}
                        </button>
                    ))}
                    {(q || category || db !== 'sqlite') && results.length > 0 && (
                        <button onClick={clear}>清除筛选</button>
                    )}
                </div>
                <section aria-label="插件列表" aria-busy={!catalog && !failed}>
                    {failed ? (
                        <div role="alert" className="store-notice">
                            <p>插件目录加载失败</p>
                            <button className="primary" onClick={reload}>
                                重试
                            </button>
                        </div>
                    ) : !catalog ? (
                        <p role="status" className="store-notice">
                            正在加载插件…
                        </p>
                    ) : !catalog.plugins.length && !offers.length ? (
                        <div role="status" className="store-notice">
                            <p>暂无上架插件</p>
                            <button className="primary" onClick={reload}>
                                刷新目录
                            </button>
                        </div>
                    ) : !results.length ? (
                        <div role="status" className="store-notice">
                            <p>没有匹配的插件</p>
                            <button className="primary" onClick={clear}>
                                清除筛选
                            </button>
                        </div>
                    ) : (
                        <>
                            <p className="sr-only" role="status">
                                找到 {results.length} 款插件
                            </p>
                            <div className="store-grid">
                                {results.map((plugin) => (
                                    <a
                                        className="store-card"
                                        id={'plugin-' + plugin.id}
                                        data-plugin-id={plugin.id}
                                        key={plugin.id}
                                        href={'/store/plugins/' + plugin.id + suffix}
                                        onClick={(event) => {
                                            if (!event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey)
                                                remember(plugin.id, suffix);
                                        }}
                                    >
                                        <div className="store-heading">
                                            <PluginIcon plugin={plugin} />
                                            <div>
                                                <h2>{plugin.name}</h2>
                                                <span>{plugin.id}</span>
                                            </div>
                                        </div>
                                        <p>{plugin.description}</p>
                                        <div className="store-facts">
                                            <span>
                                                v{plugin.version} ·{' '}
                                                {!('downloads' in plugin) ? (
                                                    <strong>官方付费 · {price(plugin.price_cents)}</strong>
                                                ) : (
                                                    formatSize(plugin.downloads[db]!.size)
                                                )}
                                            </span>
                                            <span>
                                                查看详情 <span aria-hidden="true">→</span>
                                            </span>
                                        </div>
                                    </a>
                                ))}
                            </div>
                        </>
                    )}
                </section>
            </div>
        </StoreFrame>
    );
}
