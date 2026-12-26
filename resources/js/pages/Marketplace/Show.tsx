import { useEffect } from 'react';
import { Database, StoreFrame } from '@/components/marketplace/StoreFrame';
import { Download, PackageFacts } from '@/components/marketplace/PluginDetail';
import { CopyCommand } from '@/components/marketplace/Installation';
import { PluginIcon } from '@/components/marketplace/Icons';
import { categories, drivers, packageFor, type Catalog, type Plugin, type Package } from '@/marketplace/catalog';
import { useStoreFilters } from '@/marketplace/store';

type Props = { problem: 404 | 503 } | { pluginId: string; catalog: Catalog };

function Dependencies({
    title,
    ids,
    plugins,
    suffix,
}: {
    title: string;
    ids: string[];
    plugins: Map<string, Plugin>;
    suffix: string;
}) {
    return (
        <div>
            <h2>{title}</h2>
            {!ids.length ? (
                <p>无</p>
            ) : (
                ids.map((id) => {
                    const dependency = plugins.get(id);
                    return dependency ? (
                        <a key={id} href={'/store/plugins/' + id + suffix}>
                            {dependency.name} · {id}
                        </a>
                    ) : (
                        <p key={id}>{id}（未上架）</p>
                    );
                })
            )}
        </div>
    );
}

function Install({ item }: { item: Package }) {
    const path = '"$HOME/Downloads/' + item.file.split('/').at(-1) + '"';
    return (
        <section className="store-install" key={item.file}>
            <h2>已有项目</h2>
            <ol>
                <li>
                    先备份，在项目根目录查重。已安装的插件可直接启用。
                    <CopyCommand label="复制查重命令" text="pear-admin-laravel plugin list" />
                </li>
                <li>
                    核对来源与 SHA-256，不一致时停止安装。解压审查源码、依赖与迁移。
                    <CopyCommand label="复制校验命令" text={'shasum -a 256 ' + path} />
                </li>
                <li>
                    先启用必需依赖，再安装当前插件。以下命令假设 ZIP 保存在 Downloads 目录。
                    <CopyCommand
                        label="复制安装命令"
                        text={'pear-admin-laravel plugin install --path ' + path + ' --enable'}
                    />
                </li>
                <li>
                    重启项目并登录验证。
                    <CopyCommand label="复制启动命令" text="pear-admin-laravel start" />
                </li>
            </ol>
            <a href="/docs/plugins/">安装指南 →</a>
        </section>
    );
}

export default function Show(props: Props) {
    const { db, suffix, update } = useStoreFilters();
    useEffect(() => {
        function ensureCurrent(event: PageTransitionEvent) {
            if (event.persisted) location.reload();
        }
        window.addEventListener('pageshow', ensureCurrent);
        return () => window.removeEventListener('pageshow', ensureCurrent);
    }, []);

    const back = (
        <a className="store-back" data-back href={'/store' + suffix}>
            <span aria-hidden="true">← </span>返回市场
        </a>
    );
    if ('problem' in props) {
        const failed = props.problem === 503;
        return (
            <StoreFrame>
                <div className="wrap store-notice" role="alert">
                    <h1>{failed ? '插件目录暂时不可用' : '此插件已下架或链接有误'}</h1>
                    {failed && (
                        <button className="primary" onClick={() => location.reload()}>
                            重试
                        </button>
                    )}
                    {back}
                </div>
            </StoreFrame>
        );
    }

    const plugins = new Map(props.catalog.plugins.map((plugin) => [plugin.id, plugin]));
    const plugin = plugins.get(props.pluginId)!;
    const { issue, order, download } = packageFor(plugin, db, plugins);

    return (
        <StoreFrame>
            <div className="wrap store-detail">
                {back}
                <div className="detail-grid">
                    <section className="store-about">
                        <div className="store-heading" data-plugin-id={plugin.id}>
                            <PluginIcon plugin={plugin} />
                            <div>
                                <h1>{plugin.name}</h1>
                                <span>
                                    {plugin.id} · {categories[plugin.category]} · v{plugin.version}
                                </span>
                            </div>
                        </div>
                        <p>{plugin.description}</p>
                    </section>
                    <aside aria-label="获取插件">
                        <label>
                            项目数据库
                            <Database db={db} update={update} />
                        </label>
                        {download ? (
                            <>
                                <Download item={download} name={plugin.name + ' · ' + drivers[db]} />
                                <dl>
                                    <dt>来源</dt>
                                    <dd>
                                        <a href="/marketplace/catalog.json">
                                            {typeof location !== 'undefined' ? location.origin : ''}
                                            /marketplace/catalog.json
                                        </a>
                                    </dd>
                                </dl>
                                <PackageFacts item={download} />
                            </>
                        ) : (
                            <>
                                <button disabled className="primary">
                                    下载 ZIP
                                </button>
                                <p data-issue role="alert">
                                    {issue}
                                </p>
                            </>
                        )}
                    </aside>
                    <div className="store-instructions">
                        <div className="store-dependencies">
                            <Dependencies title="必需依赖" ids={plugin.required} plugins={plugins} suffix={suffix} />
                            <Dependencies title="可选依赖" ids={plugin.optional} plugins={plugins} suffix={suffix} />
                        </div>
                        {!issue && order.length > 1 && (
                            <p data-order>安装并启用顺序　{order.map((item) => item.id).join(' → ')}</p>
                        )}
                        <section className="store-wizard">
                            <h2>新项目</h2>
                            <p>连接可信市场，在向导中勾选插件。</p>
                            <a href="/docs/connect/">接入市场向导 →</a>
                        </section>
                        {download && <Install item={download} />}
                    </div>
                </div>
            </div>
        </StoreFrame>
    );
}
