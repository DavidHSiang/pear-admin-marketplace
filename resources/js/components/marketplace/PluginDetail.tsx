import {
    drivers,
    formatSize,
    isDriver,
    packageFor,
    type Filters,
    type Driver,
    type Package,
    type Plugin,
} from '@/marketplace/catalog';
import { Installation } from './Installation';
import { Icon, PluginIcon } from './Icons';

export type DriverProps = { db: Filters['db']; locked?: Driver | null; onChange: (value: Filters['db']) => void };

export function DriverSelect({ db, onChange, locked }: DriverProps) {
    if (locked)
        return (
            <span className="driver-lock">
                <Icon name="lock" />
                项目数据库 · {drivers[locked]}
            </span>
        );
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

export function Download({ item, name }: { item: Package; name: string }) {
    return (
        <a
            data-download
            className="primary"
            href={'/marketplace/' + item.file}
            download
            aria-label={'下载 ZIP · ' + name}
        >
            <Icon name="download" />
            下载 ZIP
        </a>
    );
}

export function PackageFacts({ item }: { item: Package }) {
    return (
        <dl className="package-facts">
            <dt>文件名</dt>
            <dd>
                <code>{item.file.split('/').at(-1)}</code>
            </dd>
            <dt>大小</dt>
            <dd>
                {formatSize(item.size)}（{item.size} 字节）
            </dd>
            <dt>SHA-256</dt>
            <dd>
                <code data-sha256>{item.sha256}</code>
            </dd>
        </dl>
    );
}

function Dependencies({ title, ids, plugins }: { title: string; ids: string[]; plugins: Map<string, Plugin> }) {
    return (
        <div className="dependencies">
            <h2>{title}</h2>
            {ids.length ? (
                <ul>
                    {ids.map((id) => {
                        const target = plugins.get(id);
                        return (
                            <li key={id}>
                                {target ? (
                                    <>
                                        <a href={'#plugin/' + target.id}>{target.name}</a> <code>{id}</code>
                                    </>
                                ) : (
                                    <span>{id}（未上架）</span>
                                )}
                            </li>
                        );
                    })}
                </ul>
            ) : (
                <p>无</p>
            )}
        </div>
    );
}

type DetailProps = DriverProps & { plugin: Plugin; plugins: Map<string, Plugin> };

export function PluginDetail({ plugin, plugins, db, onChange, locked }: DetailProps) {
    const { issue, order, download } = packageFor(plugin, db, plugins);
    return (
        <div className="market-detail">
            <div>
                <div className="plugin-heading">
                    <PluginIcon plugin={plugin} />
                    <div>
                        <h1 tabIndex={-1}>{plugin.name}</h1>
                        <code>{plugin.id}</code>
                    </div>
                    <span className="version">{plugin.version}</span>
                </div>
                <p className="plugin-copy">{plugin.description}</p>
            </div>
            <aside className="download-panel" aria-label="获取插件">
                <DriverSelect db={db} locked={locked} onChange={onChange} />
                {db && download ? (
                    <>
                        <Download item={download} name={plugin.name + ' · ' + drivers[db]} />
                        <PackageFacts item={download} />
                    </>
                ) : (
                    <>
                        <button disabled className="primary">
                            下载 ZIP
                        </button>
                        {issue ? (
                            <p className="caution" role="alert">
                                <Icon name="warn" />
                                {issue}
                            </p>
                        ) : (
                            <p>
                                请先选择项目所用的数据库。此版本支持
                                {Object.entries(drivers)
                                    .filter(([key]) => isDriver(key) && plugin.downloads[key])
                                    .map(([, name]) => name)
                                    .join('、')}
                                。
                            </p>
                        )}
                    </>
                )}
            </aside>
            <div>
                <div className="dependency-grid">
                    <Dependencies title="必需依赖" ids={plugin.required} plugins={plugins} />
                    <Dependencies title="可选依赖" ids={plugin.optional} plugins={plugins} />
                </div>
                {!issue && order.length > 1 && <p className="order">按以下顺序安装并启用插件</p>}
                {!issue && order.length > 1 && (
                    <ol className="enable-order">
                        {order.map((item) => (
                            <li key={item.id}>{item.name}</li>
                        ))}
                    </ol>
                )}
                {download && <Installation item={download} />}
            </div>
        </div>
    );
}
