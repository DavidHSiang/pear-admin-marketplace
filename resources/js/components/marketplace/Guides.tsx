import { type Catalog, type Plugin, packageFor, drivers } from '@/marketplace/catalog';
import { Download, DriverSelect, PackageFacts, type DriverProps } from './PluginDetail';
import { Installation, CopyCommand } from './Installation';
import { Icon } from './Icons';

export function Guide({ plugins, db, onChange, locked }: DriverProps & { plugins: Map<string, Plugin> }) {
    const plugin = Array.from(plugins.values()).find((p) => packageFor(p, db, plugins).download);
    const item = db && plugin?.downloads[db];
    return (
        <div className="market-detail">
            <div>
                <h1 tabIndex={-1}>安装指南</h1>
                <p className="plugin-copy">
                    先核对项目使用的数据库，再下载对应的插件包。遇到必需依赖时，请按详情页中的顺序逐个安装。
                </p>
            </div>
            <aside className="download-panel" aria-label="示例插件">
                <DriverSelect db={db} locked={locked} onChange={onChange} />
                {plugin && item && db ? (
                    <>
                        <a href={'#plugin/' + plugin.id}>示例 · {plugin.name}</a>
                        <Download item={item} name={plugin.name + ' · ' + drivers[db]} />
                        <PackageFacts item={item} />
                    </>
                ) : (
                    <p>{db ? '当前数据库暂无可用示例。' : '选择数据库即可查看可用插件的安装示例。'}</p>
                )}
            </aside>
            <div>
                {item ? (
                    <Installation item={item} />
                ) : (
                    <div className="installation">
                        <h2>安装步骤</h2>
                        <ol>
                            <li>备份项目和数据库，检查 ZIP 中的源码。</li>
                            <li>核对下载文件的 SHA-256 与详情页是否一致。不一致时请停止安装。</li>
                            <li>
                                在项目根目录用 <code>pear-admin-laravel plugin install</code>{' '}
                                安装并启用已校验的源码包，然后重启项目。
                            </li>
                        </ol>
                    </div>
                )}
            </div>
        </div>
    );
}

export function Connect({ connector }: Pick<Catalog, 'connector'>) {
    const trusted =
        location.protocol === 'https:' ||
        (location.protocol === 'http:' && ['localhost', '127.0.0.1', '[::1]'].includes(location.hostname));
    const url = location.origin + '/marketplace/index.html';
    return (
        <div className="market-detail">
            <div>
                <h1 tabIndex={-1}>接入后台</h1>
                <p className="plugin-copy">
                    安装独立的市场入口后，管理员可以在 Pear Admin 中浏览与项目数据库匹配的插件。
                </p>
            </div>
            <aside className="download-panel" aria-label="后台接入包">
                {connector ? (
                    <>
                        <h2>后台接入包 · {connector.version}</h2>
                        <a className="primary" href={'/marketplace/' + connector.file} download>
                            <Icon name="download" />
                            下载后台接入包
                        </a>
                        <PackageFacts item={connector} />
                    </>
                ) : (
                    <p className="caution">
                        <Icon name="warn" />
                        后台接入包暂不可用
                    </p>
                )}
            </aside>
            <div>
                <section className="installation">
                    <h2>配置市场地址</h2>
                    <p>
                        在后台项目的 <code>.env</code> 文件中设置 <code>PEAR_MARKETPLACE_URL</code>。生产环境请使用
                        HTTPS，并确认市场已允许嵌入该后台的来源。
                    </p>
                    {trusted ? (
                        <CopyCommand text={url} label="复制入口地址" />
                    ) : (
                        <p className="caution">请通过 HTTPS 访问市场后再复制入口地址。</p>
                    )}
                </section>
                {connector && <Installation item={connector} />}
                <section className="installation">
                    <h2>开放菜单权限</h2>
                    <p>
                        重启后，为需要访问市场的角色授予 <code>system:marketplace:main</code>{' '}
                        权限。重新登录，打开「系统管理 → 插件市场」。
                    </p>
                </section>
            </div>
        </div>
    );
}
