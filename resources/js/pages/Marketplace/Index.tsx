import { useEffect, useState, useRef } from 'react';
import {
    drivers,
    categories,
    filterPlugins,
    formatSize,
    isDriver,
    isCategory,
    loadCatalog,
    packageFor,
    type Catalog,
    type Driver,
    type Filters,
    type Plugin,
} from '@/marketplace/catalog';

import { Pear, PluginIcon, Icon } from '@/components/marketplace/Icons';

type MarketProps = { catalogUrl: string };

function useCatalog(url: string) {
    const [catalog, setCatalog] = useState<Catalog>();
    const [failed, setFailed] = useState(false);
    const [attempt, setAttempt] = useState(0);

    useEffect(() => {
        const controller = new AbortController();
        loadCatalog(url, controller.signal).then(
            (result) => {
                if (!controller.signal.aborted) setCatalog(result);
            },
            () => {
                if (!controller.signal.aborted) setFailed(true);
            },
        );
        return () => controller.abort();
    }, [url, attempt]);

    function reload() {
        setFailed(false);
        setCatalog(undefined);
        setAttempt(attempt + 1);
    }

    return { catalog, failed, reload };
}

function filtersFromUrl(): Filters {
    const params = new URLSearchParams(location.search);
    const db = params.get('db') ?? '';
    const category = params.get('category') ?? '';
    return {
        q: params.get('q') ?? '',
        category: isCategory(category) ? category : '',
        db: isDriver(db) ? db : '',
    };
}

function DriverSelect({ db, onChange }: { db: Filters['db']; onChange: (value: Filters['db']) => void }) {
    return (
        <label className="driver-field">
            <span>项目数据库</span>
            <span className="driver-control">
                <Icon name="database" />
                <select
                    aria-label="项目数据库"
                    value={db}
                    onChange={({ target }) => onChange(isDriver(target.value) ? target.value : '')}
                >
                    <option value="">全部数据库</option>
                    {Object.entries(drivers).map(([key, name]) => (
                        <option key={key} value={key}>
                            {name}
                        </option>
                    ))}
                </select>
                <Icon name="down" />
            </span>
        </label>
    );
}

function PluginCard({ plugin, db }: { plugin: Plugin; db: Driver | '' }) {
    const download = packageFor(plugin, db);
    return (
        <article className="plugin-card">
            <header className="plugin-heading">
                <PluginIcon plugin={plugin} />
                <div>
                    <h2>{plugin.name}</h2>
                    <code>{plugin.id}</code>
                </div>
                <span className="version">{plugin.version}</span>
            </header>
            <p className="plugin-summary">{plugin.description}</p>
            <footer>
                {db && download ? (
                    <>
                        <span>
                            {drivers[db]} · {formatSize(download.size)}
                        </span>
                        <a
                            className="primary"
                            href={'/marketplace/' + download.file}
                            download
                            aria-label={'下载 ZIP · ' + plugin.name + ' · ' + drivers[db]}
                        >
                            <Icon name="download" />
                            下载 ZIP
                        </a>
                    </>
                ) : (
                    <>
                        <span className="platforms">
                            {Object.entries(drivers)
                                .filter(([key]) => isDriver(key) && plugin.downloads[key])
                                .map(([key, name]) => (
                                    <span key={key}>{name}</span>
                                ))}
                        </span>
                        <button className="choose" onClick={() => document.querySelector('select')?.focus()}>
                            选择数据库
                            <Icon name="right" />
                        </button>
                    </>
                )}
            </footer>
        </article>
    );
}

const initial: Filters = { q: '', category: '', db: '' };

export default function Index({ catalogUrl }: MarketProps) {
    const { catalog, failed, reload } = useCatalog(catalogUrl);
    const [filters, setFilters] = useState(initial);
    const search = useRef<HTMLInputElement>(null);
    const results = catalog && filterPlugins(catalog.plugins, filters);
    const { q, category, db } = filters;
    const filtered = q || category || db;
    const empty = catalog && !catalog.plugins.length;
    const noMatches = !empty && results?.length === 0;

    useEffect(() => {
        document.title = '插件市场 · Pear Admin';
        setFilters(filtersFromUrl());
        const restore = () => setFilters(filtersFromUrl());
        window.addEventListener('popstate', restore);
        return () => window.removeEventListener('popstate', restore);
    }, []);

    function update(changes: Partial<Filters>) {
        const next = { ...filters, ...changes };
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
        <div className="market">
            <header className="market-nav">
                <div className="market-width">
                    <button className="brand" onClick={clear}>
                        <Pear />
                        Pear Admin
                    </button>
                </div>
            </header>
            <main className="market-width">
                <div className="market-tools">
                    <div className="market-heading">
                        <h1>插件市场</h1>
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
                        />
                    </label>
                    <DriverSelect db={db} onChange={(value) => update({ db: value })} />
                </div>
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
                            <button className="primary" onClick={clear}>
                                清除筛选
                            </button>
                        </div>
                    ) : (
                        <div className="plugin-grid">
                            {results?.map((plugin) => (
                                <PluginCard key={plugin.id} plugin={plugin} db={db} />
                            ))}
                        </div>
                    )}
                </section>
            </main>
        </div>
    );
}
