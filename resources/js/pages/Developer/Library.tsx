import { usePage } from '@inertiajs/react';
import { DeveloperShell, Logout } from '@/components/developer/DeveloperShell';
import { PortalHeader, type PortalUser } from '@/components/developer/PortalHeader';
import { Digest, ThemePreview } from '@/components/developer/RevisionSummary';
import { accessLabel } from '@/marketplace/access';
import { formatSize } from '@/marketplace/catalog';
import { variants as drivers, themeTargets, type ThemeTarget, type VariantKey as Driver } from '@/types/revision';

type AuthorizedPlugin = {
    kind: 'theme' | 'plugin';
    target?: ThemeTarget;
    plugin_key: string;
    name: string;
    version: string;
    access: 'private' | 'paid';
    price_cents: number;
    revision_id: number;
    downloads: { driver: Driver; size: number; sha256: string }[];
};

type LibraryProps = {
    user: PortalUser;
    status: string | null;
    plugins: AuthorizedPlugin[];
};

function Authorized({ plugin }: { plugin: AuthorizedPlugin }) {
    return (
        <section className="dev-panel">
            <h2>{plugin.name}</h2>
            {plugin.kind === 'theme' && <ThemePreview id={plugin.revision_id} name={plugin.name} />}
            <p className="hint">
                {plugin.target && themeTargets[plugin.target] + ' · '}
                {plugin.plugin_key} · v{plugin.version} · {accessLabel(plugin)}
            </p>
            {plugin.downloads.map((item) => (
                <div key={item.driver} className="access-row">
                    <div>
                        <strong>{drivers[item.driver]}</strong> · {formatSize(item.size)}
                        <Digest value={item.sha256} />
                    </div>
                    <a
                        className="secondary"
                        href={'/developer/library/' + plugin.revision_id + '/' + item.driver}
                        aria-label={'下载 ' + plugin.name + ' · ' + drivers[item.driver] + ' ZIP'}
                    >
                        下载 ZIP
                    </a>
                </div>
            ))}
        </section>
    );
}

export default function Library({ user, status, plugins }: LibraryProps) {
    const { marketUrl } = usePage<{ marketUrl: string }>().props;
    return (
        <DeveloperShell title="个人插件库" status={status} actions={<Logout />}>
            <PortalHeader user={user} current="developer/library" />
            <div className="portal-title">
                <h1>个人插件库</h1>
                <p className="hint">
                    {user.email} · {plugins.length} 款可下载
                </p>
            </div>
            <div className="portal-stack">
                {plugins.map((plugin) => (
                    <Authorized plugin={plugin} key={plugin.plugin_key} />
                ))}
                {!plugins.length && (
                    <div className="dev-panel portal-empty">
                        <strong>还没有可下载的插件</strong>
                        <a href={marketUrl}>浏览插件市场 →</a>
                    </div>
                )}
            </div>
        </DeveloperShell>
    );
}
