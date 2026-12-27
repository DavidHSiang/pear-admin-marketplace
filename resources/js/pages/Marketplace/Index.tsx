import { useEffect, useState, useRef } from 'react';
import {
    drivers,
    categories,
    filterPlugins,
    formatSize,
    isDriver,
    isCategory,
    packageFor,
    type Driver,
    type Filters,
    type Plugin,
    type Listing,
    type Offer,
} from '@/marketplace/catalog';

import { price } from '@/marketplace/access';
import { useCatalog } from '@/marketplace/useCatalog';
import { Download, DriverSelect, PluginDetail } from '@/components/marketplace/PluginDetail';
import { Guide, Connect } from '@/components/marketplace/Guides';
import { Pear, PluginIcon, Icon } from '@/components/marketplace/Icons';

type MarketProps = {
    catalogUrl: string;
    offers?: Offer[];
    embedMode: 'standalone' | 'invalid' | 'locked';
    lockedDriver: Driver | null;
};

function filtersFromUrl(locked: Driver | null): Filters & { invalidDb: boolean } {
    const params = new URLSearchParams(location.search);
    const [first, ...rest] = params.getAll('db');
    const db = first && !rest.length && isDriver(first) ? first : '';
    const category = params.get('category') ?? '';
    return {
        q: params.get('q') ?? '',
        category: isCategory(category) ? category : '',
        db: locked ?? db,
        invalidDb: !locked && first !== undefined && !db,
    };
}

function PluginCard({ plugin, db, plugins }: { plugin: Listing; db: Driver | ''; plugins: Map<string, Plugin> }) {
    const offer = import.meta.env.MODE !== 'static' && !('downloads' in plugin) ? plugin : null;
    const { download, issue } = 'downloads' in plugin ? packageFor(plugin, db, plugins) : {};
    const href =
        import.meta.env.MODE !== 'static' && offer ? '/marketplace/plugins/' + offer.id : '#plugin/' + plugin.id;
    return (
        <article className="plugin-card">
            <header className="plugin-heading">
                <PluginIcon plugin={plugin} />
                <div>
                    <h2>
                        <a id={'title-' + plugin.id} href={href}>
                            {plugin.name}
                        </a>
                    </h2>
                    <code>{plugin.id}</code>
                </div>
                <span className="version">{plugin.version}</span>
            </header>
            <p className="plugin-summary">{plugin.description}</p>
            <footer>
                {offer ? (
                    <>
                        <strong>官方付费 · {price(offer.price_cents)}</strong>
                        <a className="choose" href={href}>
                            查看详情
                            <Icon name="right" />
                        </a>
                    </>
                ) : db && download ? (
                    <>
                        <span>
                            {drivers[db]} · {formatSize(download.size)}
                        </span>
                        <Download item={download} name={plugin.name + ' · ' + drivers[db]} />
                    </>
                ) : issue ? (
                    <span className="caution">
                        <Icon name="warn" />
                        {issue}
                    </span>
                ) : (
                    <>
                        <span className="platforms">
                            {Object.entries(drivers)
                                .filter(([key]) => isDriver(key) && 'downloads' in plugin && plugin.downloads[key])
                                .map(([key, name]) => (
                                    <span key={key}>{name}</span>
                                ))}
                        </span>
                        <a className="choose" href={href}>
                            选择数据库
                            <Icon name="right" />
                        </a>
                    </>
                )}
            </footer>
        </article>
    );
}

function pluginId(hash: string) {
    if (!hash.startsWith('#plugin/')) return;
    try {
        return decodeURIComponent(hash.slice(8));
    } catch {
        return '';
    }
}

const initial: Filters = { q: '', category: '', db: '' };

export default function Index({ catalogUrl, embedMode, lockedDriver, offers = [] }: MarketProps) {
    useEffect(() => {
        document.title = '插件市场 · Pear Admin';
    }, []);
    if (embedMode === 'invalid' || (embedMode === 'locked' && (!lockedDriver || !isDriver(lockedDriver)))) {
        return (
            <div className="market is-embedded">
                <main className="market-width">
                    <div role="alert" className="market-notice">
                        <h1>无法确认项目数据库，请从后台重新打开</h1>
                    </div>
                </main>
            </div>
        );
    }
    return (
        <Market
            catalogUrl={catalogUrl}
            offers={import.meta.env.MODE !== 'static' && embedMode === 'standalone' ? offers : []}
            locked={embedMode === 'locked' ? lockedDriver : null}
        />
    );
}

function Market({ catalogUrl, locked, offers }: { catalogUrl: string; locked: Driver | null; offers: Offer[] }) {
    const { catalog, failed, reload } = useCatalog(catalogUrl);
    const [filters, setFilters] = useState(initial);
    const [hash, setHash] = useState('');
    const plugins = new Map(catalog?.plugins.map((plugin) => [plugin.id, plugin]));
    const id = pluginId(hash);
    const selected = id !== undefined ? plugins.get(id) : undefined;
    const search = useRef<HTMLInputElement>(null);
    const results = catalog && filterPlugins(catalog.plugins, { ...filters, db: locked ?? filters.db }, offers);
    const { q, category } = filters;
    const db = locked ?? filters.db;
    const [invalidDb, setInvalidDb] = useState(false);
    const filtered = q || category || (!locked && db) || invalidDb;
    const empty = catalog && !catalog.plugins.length && !offers.length;
    const noMatches = !empty && results?.length === 0;

    useEffect(() => {
        const pageState = history.state;
        function restore() {
            if (history.state === null && pageState) history.replaceState(pageState, '');
            const { invalidDb, ...next } = filtersFromUrl(locked);
            setInvalidDb(invalidDb);
            setFilters(next);
            setHash(location.hash);
        }
        restore();
        window.addEventListener('marketplace:restore', restore);
        window.addEventListener('hashchange', restore);
        return () => {
            window.removeEventListener('marketplace:restore', restore);
            window.removeEventListener('hashchange', restore);
        };
    }, [locked]);

    const previousHash = useRef('');
    useEffect(() => {
        if (!catalog) return;
        const heading = document.querySelector('main h1');
        document.title = (heading?.textContent || '插件市场') + ' · Pear Admin';
        if (previousHash.current !== hash) {
            const from = pluginId(previousHash.current);
            const returning = hash === '' || hash === '#market';
            const card = returning && from ? document.getElementById('title-' + from) : null;
            if (card) {
                card.focus();
                card.scrollIntoView({ block: 'nearest' });
            } else if (heading instanceof HTMLElement) {
                heading.focus({ preventScroll: true });
                window.scrollTo(0, 0);
            }
            previousHash.current = hash;
        }
    }, [hash, catalog]);

    useEffect(() => {
        function shortcut(event: KeyboardEvent) {
            if (
                event.key !== '/' ||
                event.defaultPrevented ||
                event.isComposing ||
                event.ctrlKey ||
                event.metaKey ||
                event.altKey ||
                event.shiftKey ||
                !search.current
            )
                return;
            if (
                event.target instanceof HTMLElement &&
                (event.target.isContentEditable || event.target.closest('input,select,textarea,[role="textbox"]'))
            )
                return;
            event.preventDefault();
            search.current.focus();
        }
        window.addEventListener('keydown', shortcut);
        return () => window.removeEventListener('keydown', shortcut);
    }, []);

    function update(changes: Partial<Filters>) {
        const next = { ...filters, ...changes };
        if (locked) next.db = locked;
        setInvalidDb(false);
        const url = new URL(location.href);
        for (const [key, value] of Object.entries(next)) {
            if (value) url.searchParams.set(key, value);
            else url.searchParams.delete(key);
        }
        history.replaceState(history.state, '', url);
        setFilters(next);
    }

    function clear() {
        update(initial);
        search.current?.focus();
    }

    return (
        <div className={locked ? 'market is-embedded' : 'market'}>
            <a
                className="skip-link"
                href="#market-content"
                onClick={(event) => {
                    event.preventDefault();
                    document.getElementById('market-content')?.focus();
                }}
            >
                跳到内容
            </a>
            {!locked && (
                <header className="market-nav">
                    <div className="market-width">
                        <a className="brand" href="#market">
                            <Pear />
                            Pear Admin
                        </a>
                        <nav aria-label="市场导航">
                            {import.meta.env.MODE !== 'static' && <a href="/marketplace/themes">主题市场</a>}
                            <a href="#guide" aria-current={hash === '#guide' ? 'page' : undefined}>
                                <Icon name="book" />
                                安装指南
                            </a>
                            <a href="#connect" aria-current={hash === '#connect' ? 'page' : undefined}>
                                <Icon name="plug" />
                                接入后台
                            </a>
                            {import.meta.env.MODE !== 'static' && (
                                <a href="/developer" className="portal-link">
                                    开发者中心
                                </a>
                            )}
                        </nav>
                    </div>
                </header>
            )}
            <main id="market-content" tabIndex={-1} className="market-width">
                {locked && hash !== '#guide' && (
                    <a className="embedded-guide" href="#guide">
                        <Icon name="book" />
                        安装指南
                    </a>
                )}
                {(id !== undefined || hash === '#guide' || (!locked && hash === '#connect')) && catalog ? (
                    <>
                        <a className="back" href="#market">
                            <Icon name="right" />
                            返回市场
                        </a>
                        {hash === '#guide' ? (
                            <Guide
                                plugins={plugins}
                                db={db}
                                locked={locked}
                                onChange={(value) => update({ db: value })}
                            />
                        ) : hash === '#connect' ? (
                            <Connect connector={catalog.connector} />
                        ) : selected ? (
                            <PluginDetail
                                plugin={selected}
                                plugins={plugins}
                                db={db}
                                locked={locked}
                                onChange={(value) => update({ db: value })}
                            />
                        ) : (
                            <h1 tabIndex={-1} className="market-notice">
                                此插件已下架或链接有误
                            </h1>
                        )}
                    </>
                ) : (
                    <>
                        <div className="market-tools">
                            <div className="market-heading">
                                <h1 tabIndex={-1}>插件市场</h1>
                                <span aria-live="polite">{results && results.length + ' 款'}</span>
                            </div>
                            <label className="market-search">
                                <Icon name="search" />
                                <input
                                    ref={search}
                                    type="search"
                                    value={q}
                                    onChange={(event) => update({ q: event.target.value })}
                                    aria-label="搜索名称或 ID"
                                    placeholder="搜索名称或 ID"
                                    aria-keyshortcuts="/"
                                />
                                <kbd aria-hidden="true">/</kbd>
                            </label>
                            <DriverSelect db={db} locked={locked} onChange={(value) => update({ db: value })} />
                        </div>
                        {invalidDb && (
                            <p className="caution">
                                <Icon name="warn" />
                                项目数据库参数无效，请重新选择或清除筛选。
                            </p>
                        )}
                        <div className="market-filters">
                            <div role="group" aria-label="插件分类">
                                {Object.entries({ '': '全部', ...categories }).map(([key, label]) => (
                                    <button
                                        aria-pressed={key === category}
                                        key={key}
                                        onClick={() => update({ category: isCategory(key) ? key : '' })}
                                    >
                                        {label}
                                    </button>
                                ))}
                            </div>
                            {filtered && !noMatches && (
                                <button className="text-button" onClick={clear}>
                                    <Icon name="reset" />
                                    清除筛选
                                </button>
                            )}
                        </div>
                        <section aria-label="插件列表" aria-busy={!catalog && !failed}>
                            {failed ? (
                                <div role="alert" className="market-notice">
                                    <p>
                                        <Icon name="warn" />
                                        插件目录加载失败
                                    </p>
                                    <button className="primary" onClick={reload}>
                                        重试
                                    </button>
                                </div>
                            ) : !catalog ? (
                                <p role="status" className="market-notice">
                                    正在加载插件…
                                </p>
                            ) : empty ? (
                                <div role="status" className="market-notice">
                                    <p>暂无上架插件</p>
                                    <button className="primary" onClick={reload}>
                                        刷新目录
                                    </button>
                                </div>
                            ) : noMatches ? (
                                <div role="status" className="market-notice">
                                    <p>没有匹配的插件</p>
                                    {locked && <span>当前项目使用 {drivers[locked]}</span>}
                                    <button className="primary" onClick={clear}>
                                        清除筛选
                                    </button>
                                </div>
                            ) : (
                                <div className="plugin-grid">
                                    {results?.map((plugin) => (
                                        <PluginCard key={plugin.id} plugin={plugin} db={db} plugins={plugins} />
                                    ))}
                                </div>
                            )}
                        </section>
                    </>
                )}
            </main>
        </div>
    );
}
