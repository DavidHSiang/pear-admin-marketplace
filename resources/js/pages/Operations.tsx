import { Form, Link } from '@inertiajs/react';
import { useState } from 'react';
import { DeveloperShell, Logout, Notice, focusError } from '@/components/developer/DeveloperShell';
import { PortalHeader, type PortalUser } from '@/components/developer/PortalHeader';
import { DateFields } from '@/components/developer/DateFields';
import { Digest } from '@/components/developer/RevisionSummary';
import { variants as drivers, type VariantKey as Driver } from '@/types/revision';
import '../../css/operations.css';

type Mode = 'delist' | 'withdraw';
type Entry = {
    path: string;
    plugin_key: string;
    version: string;
    driver: Driver | 'connector';
    sha256: string;
    active: boolean;
};
type Preview = { mode: Mode; path: string; generation: number; digest: string; affected: string[]; paths: string[] };
type EventRow = {
    action: string;
    actor: string;
    reason: string;
    revision_id: number | null;
    original_revision_id: number | null;
    generation: number | null;
    from_snapshot_id: number | null;
    to_snapshot_id: number | null;
    path: string | null;
    created_at: string;
};
type Filters = { from: string; to: string; actor: string; revision: string };
type Props = {
    user: PortalUser;
    status: string | null;
    filters: Filters;
    packages: Entry[];
    events: EventRow[];
    preview: Preview | null;
};

const actions: Record<string, string> = {
    submitted: '投稿送审',
    returned: '退回修改',
    published: '发布',
    theme_published: '发布主题',
    restricted_published: '发布官方付费插件',
    activated: '激活目录',
    initialized: '初始化禁用记录',
    delisted: '下架',
    withdrawn: '紧急撤回',
    restored: '恢复',
    repaired: '修复禁用记录',
    rollback: '快照回退',
};
const packages = { ...drivers, connector: '入口包' };
const targets = {
    delist: { title: '常规下架', verb: '下架', scope: '停用所选下载路径。下架后，旧链接也无法下载。' },
    withdraw: { title: '紧急撤回', verb: '撤回', scope: '封禁相同 SHA-256 的所有包，包括历史版本中的其他下载路径。' },
};

function Selection({ mode, entries }: { mode: Mode; entries: Entry[] }) {
    const [path, setPath] = useState('');
    const selected = entries.find((entry) => entry.path === path);
    const { title, verb, scope } = targets[mode];
    return (
        <section className="dev-panel">
            <h2>{title}</h2>
            <p className="hint">{scope}</p>
            <Form method="get" action="/operations" className="field-stack" onError={focusError} disableWhileProcessing>
                {({ errors, processing }) => (
                    <>
                        <input type="hidden" name="mode" value={mode} />
                        <div className="field">
                            <label htmlFor={mode}>{verb}路径</label>
                            <select
                                name="path"
                                id={mode}
                                required
                                value={path}
                                onChange={(event) => setPath(event.target.value)}
                                aria-invalid={!!errors.path}
                            >
                                <option value="">{entries.length ? '选择安装包' : '暂无可操作的安装包'}</option>
                                {entries.map((entry) => (
                                    <option value={entry.path} key={entry.path}>
                                        {entry.plugin_key} · {entry.version} · {packages[entry.driver]} ·{' '}
                                        {entry.active ? '当前' : '历史'} · {entry.sha256.slice(0, 8)}
                                    </option>
                                ))}
                            </select>
                            <Notice>{errors.path || errors.mode || errors.preview}</Notice>
                        </div>
                        {selected && (
                            <div>
                                <code>{selected.path}</code>
                                <Digest value={selected.sha256} />
                            </div>
                        )}
                        <button className="secondary" type="submit" disabled={processing || !selected}>
                            预览{verb}
                        </button>
                    </>
                )}
            </Form>
        </section>
    );
}

function Confirm({ preview }: { preview: Preview }) {
    const { mode, path, generation, digest } = preview;
    const { title, scope, verb } = targets[mode];
    return (
        <section className="dev-panel operation-confirm">
            <h2>{title} · 确认影响范围</h2>
            <code>{path}</code>
            <p className="long-copy">{scope} 操作生效后，回滚目录也无法恢复这些下载。</p>
            <h3>受影响的插件和依赖</h3>
            <ul>
                {preview.affected.map((item, index) => (
                    <li key={index}>{item}</li>
                ))}
            </ul>
            {!preview.affected.length && <p className="hint">不影响当前目录中的其他插件。</p>}
            <details open>
                <summary>将禁用 {preview.paths.length} 条下载路径</summary>
                <ul>
                    {preview.paths.map((value) => (
                        <li key={value}>
                            <code>{value}</code>
                        </li>
                    ))}
                </ul>
            </details>
            <Form
                method="post"
                action="/operations/withdrawals"
                disableWhileProcessing
                className="field-stack"
                onError={focusError}
                options={{ preserveScroll: true }}
                transform={(data) => ({ mode, path, generation, digest, reason: data.reason })}
            >
                {({ errors, processing }) => (
                    <>
                        <div className="field">
                            <label htmlFor="reason">操作原因</label>
                            <textarea
                                name="reason"
                                id="reason"
                                required
                                rows={3}
                                maxLength={2000}
                                aria-invalid={!!errors.reason}
                            />
                            <Notice>{errors.reason}</Notice>
                        </div>
                        <Notice>{errors.preview || errors.path || errors.mode}</Notice>
                        <div className="actions">
                            <button
                                type="submit"
                                disabled={
                                    processing ||
                                    !preview.paths.length ||
                                    !!(errors.preview || errors.path || errors.mode)
                                }
                                className="danger"
                            >
                                确认{verb}
                            </button>
                            <Link href="/operations">
                                {errors.preview || errors.path || errors.mode ? '重新选择' : '取消'}
                            </Link>
                        </div>
                    </>
                )}
            </Form>
        </section>
    );
}

function Audit({ filters, events }: Pick<Props, 'filters' | 'events'>) {
    return (
        <section className="dev-panel" id="audit">
            <h2>审计记录</h2>
            <Form
                method="get"
                action="/operations"
                key={JSON.stringify(filters)}
                disableWhileProcessing
                onError={focusError}
                className="audit-search"
            >
                {({ processing, errors }) => (
                    <>
                        <DateFields filters={filters} errors={errors} />
                        {(['actor', 'revision'] as const).map((key) => (
                            <div key={key} className="field">
                                <label htmlFor={key}>{key === 'actor' ? '操作者' : '修订 ID'}</label>
                                <input
                                    type="text"
                                    inputMode={key === 'revision' ? 'numeric' : undefined}
                                    name={key}
                                    id={key}
                                    defaultValue={filters[key]}
                                    maxLength={key === 'actor' ? 255 : 19}
                                    pattern={key === 'revision' ? '[1-9][0-9]{0,18}' : undefined}
                                    title={key === 'revision' ? '请填写正整数修订 ID。' : undefined}
                                    onInput={(event) => {
                                        const input = event.currentTarget;
                                        if (key === 'revision')
                                            input.setCustomValidity(
                                                input.value.length === 19 && input.value > '9223372036854775807'
                                                    ? '修订 ID 超出范围。'
                                                    : '',
                                            );
                                    }}
                                    aria-invalid={!!errors[key]}
                                />
                                <Notice>{errors[key]}</Notice>
                            </div>
                        ))}
                        <div className="actions">
                            <button type="submit" disabled={processing} className="primary">
                                查询
                            </button>
                            <Link href="/operations">重置</Link>
                        </div>
                    </>
                )}
            </Form>
            {!events.length ? (
                <p className="hint">当前范围内暂无审计记录。</p>
            ) : (
                <ol className="audit-records">
                    {events.map((event, index) => (
                        <li key={index}>
                            <div>
                                <strong>{actions[event.action] ?? event.action}</strong>
                                <time dateTime={event.created_at}>
                                    {new Date(event.created_at).toLocaleString('zh-CN')}
                                </time>
                            </div>
                            <div>
                                <p>
                                    {event.actor}
                                    {event.original_revision_id !== null
                                        ? ' · 恢复前修订 ID ' + event.original_revision_id
                                        : event.revision_id !== null && ' · 修订 ID ' + event.revision_id}
                                    {event.generation !== null && ' · 目录代次 ' + event.generation}
                                </p>
                                {(event.from_snapshot_id || event.to_snapshot_id) && (
                                    <p className="hint">
                                        快照 {event.from_snapshot_id ? '#' + event.from_snapshot_id : '无'} →{' '}
                                        {event.to_snapshot_id ? '#' + event.to_snapshot_id : '无'}
                                    </p>
                                )}
                                {event.path && <code>{event.path}</code>}
                                {event.reason && <p className="long-copy">{event.reason}</p>}
                            </div>
                        </li>
                    ))}
                </ol>
            )}
        </section>
    );
}

export default function Operations({ user, status, filters, packages: entries, events, preview }: Props) {
    return (
        <DeveloperShell title="运营中心" status={status} actions={<Logout />}>
            <PortalHeader current="operations" user={user} />
            <div className="portal-title panel-heading">
                <h1>运营中心</h1>
                <a href="#audit">查看审计记录</a>
            </div>
            <div className="portal-stack">
                {preview ? (
                    <Confirm preview={preview} key={preview.digest} />
                ) : (
                    <div className="operations-grid">
                        <Selection mode="delist" entries={entries} />
                        <Selection mode="withdraw" entries={entries} />
                    </div>
                )}
                <Audit filters={filters} events={events} />
            </div>
        </DeveloperShell>
    );
}
