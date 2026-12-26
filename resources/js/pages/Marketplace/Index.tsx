import { useEffect, useState } from 'react';
import { drivers, isDriver, loadCatalog, packageFor, type Catalog, type Driver } from '@/marketplace/catalog';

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

export default function Index({ catalogUrl }: MarketProps) {
    const { catalog, failed, reload } = useCatalog(catalogUrl);
    const [db, setDb] = useState<Driver | ''>('');

    return (
        <main>
            <h1>插件市场</h1>
            <label>
                项目数据库
                <select value={db} onChange={({ target }) => setDb(isDriver(target.value) ? target.value : '')}>
                    <option value="">全部数据库</option>
                    {Object.entries(drivers).map(([key, name]) => (
                        <option value={key} key={key}>
                            {name}
                        </option>
                    ))}
                </select>
            </label>
            {failed ? (
                <p role="alert">
                    插件目录加载失败 <button onClick={reload}>重试</button>
                </p>
            ) : !catalog ? (
                <p role="status">正在加载插件…</p>
            ) : (
                catalog.plugins.map((plugin) => {
                    const download = packageFor(plugin, db);
                    return (
                        <article key={plugin.id}>
                            <h2>{plugin.name}</h2>
                            <code>{plugin.id}</code>
                            <span>{plugin.version}</span>
                            {db && download && (
                                <a
                                    href={'/marketplace/' + download.file}
                                    download
                                    aria-label={`下载 ZIP · ${plugin.name} · ${drivers[db]}`}
                                >
                                    下载 ZIP
                                </a>
                            )}
                        </article>
                    );
                })
            )}
        </main>
    );
}
