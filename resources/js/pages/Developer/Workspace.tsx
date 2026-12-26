import { Link } from '@inertiajs/react';
import { useState } from 'react';
import { DeveloperShell, Logout } from '@/components/developer/DeveloperShell';
import { PluginForm, PluginProfile, type Plugin, type PluginSummary } from '@/components/developer/PluginProfile';
import { Icon, PluginIcon } from '@/components/marketplace/Icons';

import { Versions } from '@/components/developer/Versions';
import type { Version } from '@/types/revision';

const roles = { developer: '开发者', reviewer: '审核人', operator: '运营' };
type WorkspaceProps = {
    user: { id: number; name: string; email: string; role: keyof typeof roles };
    plugins: PluginSummary[];
    plugin: Plugin | null;
    status: string | null;
    versions?: Version[];
};

export default function Workspace({ user, plugins, plugin, status, versions = [] }: WorkspaceProps) {
    const [editor, setEditor] = useState<'create' | 'edit' | null>(null);
    const active = editor === 'create' ? null : plugin;
    const showList = !editor && !active;
    const openEditor = (mode: 'create' | 'edit') => {
        setEditor(mode);
        requestAnimationFrame(() => document.getElementById(mode === 'create' ? 'plugin-key' : 'plugin-name')?.focus());
    };
    return (
        <DeveloperShell title={active?.name ?? '开发者中心'} status={status} actions={<Logout />}>
            <div className="workspace-head">
                <strong>开发者中心</strong>
                <p>
                    {user.name} · {roles[user.role]}
                </p>
            </div>
            <div className={'workspace' + (showList ? '' : ' has-selection')}>
                <aside aria-label="我的插件">
                    <div className="panel-heading">
                        <h2>我的插件</h2>
                        <span>{plugins.length}</span>
                    </div>
                    <button
                        type="button"
                        className={showList ? 'primary' : 'secondary'}
                        onClick={() => openEditor('create')}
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
                    {editor ? (
                        <PluginForm key={editor} plugin={active} close={() => setEditor(null)} />
                    ) : active ? (
                        <>
                            <PluginProfile plugin={active} edit={() => openEditor('edit')} />
                            <Versions key={active.id} pluginId={active.id} versions={versions} />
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
