import { Link } from '@inertiajs/react';
import { useLayoutEffect, useState } from 'react';
import { DeveloperShell, Logout } from '@/components/developer/DeveloperShell';
import { accessLabel } from '@/marketplace/access';
import { PluginForm, PluginProfile, type Plugin, type PluginSummary } from '@/components/developer/PluginProfile';
import { Icon, PluginIcon } from '@/components/marketplace/Icons';

import { Versions } from '@/components/developer/Versions';
import type { Version } from '@/types/revision';

import { PortalHeader, type PortalUser } from '@/components/developer/PortalHeader';
type WorkspaceProps = {
    user: PortalUser;
    plugins: PluginSummary[];
    plugin: Plugin | null;
    status: string | null;
    versions?: Version[];
    can_publish_paid?: boolean;
};

export default function Workspace({
    user,
    plugins,
    plugin,
    status,
    versions = [],
    can_publish_paid: canPublishPaid = false,
}: WorkspaceProps) {
    const [editor, setEditor] = useState<'create' | 'edit' | null>(null);
    const active = editor === 'create' ? null : plugin;
    const showList = !editor && !active;
    const readOnly = active?.access === 'paid' && !canPublishPaid;
    useLayoutEffect(() => {
        if (editor) document.getElementById(editor === 'create' ? 'plugin-key' : 'plugin-name')?.focus();
    }, [editor]);
    return (
        <DeveloperShell title={active?.name ?? '开发者中心'} status={status} actions={<Logout />}>
            <PortalHeader user={user} current="developer" />
            <div className={'workspace' + (showList ? '' : ' has-selection')}>
                <aside aria-label="我的插件">
                    <div className="panel-heading">
                        <h2>我的插件</h2>
                        <span>{plugins.length}</span>
                    </div>
                    <button
                        type="button"
                        className={showList ? 'primary' : 'secondary'}
                        onClick={() => setEditor('create')}
                    >
                        新建插件
                    </button>
                    {plugins.length > 0 && (
                        <nav aria-label="插件列表">
                            {plugins.map((item) => (
                                <Link
                                    key={item.id}
                                    href={'/developer/plugins/' + item.id}
                                    aria-current={active?.id === item.id ? 'page' : undefined}
                                >
                                    <PluginIcon plugin={{ id: item.plugin_key, category: item.category }} />
                                    <span>
                                        {item.name}
                                        <code>{item.plugin_key}</code>
                                        {item.access !== 'free' && (
                                            <span className="access-label">{accessLabel(item)}</span>
                                        )}
                                    </span>
                                </Link>
                            ))}
                        </nav>
                    )}
                </aside>
                <div className="workspace-body">
                    {!showList && (
                        <Link className="list-return" href="/developer/plugins">
                            <Icon name="right" />
                            返回列表
                        </Link>
                    )}
                    {editor && !readOnly ? (
                        <PluginForm
                            key={editor + String(canPublishPaid)}
                            plugin={active}
                            canPublishPaid={canPublishPaid}
                            close={() => setEditor(null)}
                        />
                    ) : active ? (
                        <>
                            <PluginProfile plugin={active} edit={readOnly ? undefined : () => setEditor('edit')} />
                            <Versions
                                key={active.id + '-' + readOnly}
                                readOnly={readOnly}
                                personal={active.access === 'private'}
                                pluginId={active.id}
                                versions={versions}
                            />
                        </>
                    ) : (
                        <section className="dev-panel welcome-panel">
                            <Icon name="plug" />
                            <h1>{plugins.length ? '管理插件' : '还没有插件'}</h1>
                            <p>{plugins.length ? '从列表中选择插件，查看资料和版本。' : '新建插件，填写名称和 ID。'}</p>
                        </section>
                    )}
                </div>
            </div>
        </DeveloperShell>
    );
}
