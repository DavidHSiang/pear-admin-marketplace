import { Form, Link, router } from '@inertiajs/react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { Version } from '@/types/revision';
import { focusError, Notice } from './DeveloperShell';
import { RevisionHistory, RevisionMeta, RevisionContents, revisionLabel } from './RevisionSummary';
import { RevisionEditor } from './RevisionEditor';
import { ValidationReport } from './ValidationReport';

function CreateVersion({ path, cancel, saved }: { path: string; cancel: () => void; saved: () => void }) {
    return (
        <Form
            className="field-stack"
            action={path}
            method="post"
            disableWhileProcessing
            onError={focusError}
            onSuccess={saved}
            options={{ preserveScroll: true }}
        >
            {({ errors, processing }) => (
                <>
                    <div className="field">
                        <label htmlFor="version">版本号</label>
                        <input
                            name="version"
                            id="version"
                            maxLength={128}
                            spellCheck="false"
                            required
                            aria-invalid={!!errors.version}
                        />
                        <small>请与 plugin.toml 中的版本号一致，保存后不可修改。</small>
                        <Notice>{errors.version}</Notice>
                    </div>
                    <div className="field">
                        <label htmlFor="changelog">更新说明</label>
                        <textarea
                            name="changelog"
                            id="changelog"
                            maxLength={10000}
                            rows={3}
                            aria-invalid={!!errors.changelog}
                        />
                        <Notice>{errors.changelog}</Notice>
                    </div>
                    <div className="actions">
                        <button type="submit" className="primary" disabled={processing}>
                            保存版本
                        </button>
                        <button type="button" onClick={cancel}>
                            取消
                        </button>
                    </div>
                </>
            )}
        </Form>
    );
}

function useRevisionStatus(revisionId: number | undefined, pending: boolean) {
    const [busy, setProcessing] = useState(false);
    const [failed, setFailed] = useState<number>();
    const cancelPoll = useRef<VoidFunction | undefined>(undefined);

    function setBusy(next: boolean) {
        if (next) cancelPoll.current?.();
        setProcessing(next);
    }

    useEffect(() => {
        if (!pending || busy || !revisionId) return;
        const failure = () => {
            setFailed(revisionId);
            return false;
        };
        const poll = router.poll(
            2500,
            {
                only: ['versions'],
                showProgress: false,
                onCancelToken: (token) => {
                    cancelPoll.current = token.cancel;
                },
                onSuccess: () => setFailed(undefined),
                onNetworkError: failure,
                onHttpException: failure,
            },
            { autoStart: document.hasFocus(), background: 'pause', mode: 'rest' },
        );
        function pause() {
            poll.stop();
            cancelPoll.current?.();
        }
        window.addEventListener('blur', pause);
        window.addEventListener('focus', poll.start);
        return () => {
            window.removeEventListener('blur', pause);
            window.removeEventListener('focus', poll.start);
            poll.destroy();
            cancelPoll.current?.();
            cancelPoll.current = undefined;
        };
    }, [revisionId, pending, busy]);

    function refresh() {
        const failure = () => {
            setFailed(revisionId);
            return false;
        };
        router.reload({
            only: ['versions', 'plugin', 'plugins', 'user', 'can_publish_paid', 'can_publish_private'],
            onStart: () => setBusy(true),
            onFinish: () => setBusy(false),
            onSuccess: () => setFailed(undefined),
            onNetworkError: failure,
            onHttpException: failure,
        });
    }
    return { busy, setBusy, refresh, refreshFailed: !!revisionId && failed === revisionId };
}

export function Versions({
    pluginId,
    versions,
    personal,
    readOnly,
}: {
    pluginId: number;
    versions: Version[];
    personal: boolean;
    readOnly: boolean;
}) {
    const [creating, setCreating] = useState(false);
    const [selected, setSelected] = useState<number>();
    const current = versions.find((version) => version.id === selected) ?? versions[0];
    const head = current?.revisions.find((revision) => revision.id === current.head_revision_id);
    const { busy, setBusy, refresh, refreshFailed } = useRevisionStatus(
        head?.id,
        !creating && head?.state === 'pending',
    );
    const path = '/developer/plugins/' + pluginId + '/versions';
    const canEdit =
        !readOnly &&
        head &&
        !current.published_revision_id &&
        ['draft', 'pending', 'ready', 'invalid', 'interrupted', 'returned'].includes(head.state);
    useLayoutEffect(() => {
        if (creating) document.getElementById('version')?.focus();
    }, [creating]);
    return (
        <>
            <section className="dev-panel versions">
                <div className="panel-heading">
                    <h2>{creating ? '新建版本' : '插件版本'}</h2>
                    {!creating && !readOnly && (
                        <button
                            type="button"
                            className={current ? 'secondary' : 'primary'}
                            disabled={busy}
                            onClick={() => setCreating(true)}
                        >
                            新建版本
                        </button>
                    )}
                </div>
                {creating ? (
                    <CreateVersion
                        path={path}
                        cancel={() => setCreating(false)}
                        saved={() => {
                            setSelected(undefined);
                            setCreating(false);
                        }}
                    />
                ) : current && head ? (
                    <>
                        <div className="version-line">
                            <select
                                aria-label="选择版本"
                                disabled={busy}
                                value={current.id}
                                onChange={(event) => setSelected(Number(event.target.value))}
                            >
                                {versions.map((v) => (
                                    <option key={v.id} value={v.id}>
                                        {v.version}
                                    </option>
                                ))}
                            </select>
                            <span>修订 {head.revision_no}</span>
                            <strong aria-live="polite" className={'state ' + head.state}>
                                {revisionLabel(head, personal)}
                            </strong>
                            {personal && head.state === 'published' && (
                                <Link href="/developer/library">前往个人插件库 →</Link>
                            )}
                            <button type="button" disabled={busy} onClick={refresh}>
                                刷新状态
                            </button>
                        </div>
                        {refreshFailed && <Notice>未能读取最新状态，请稍后刷新。</Notice>}
                        <ValidationReport report={head.validation_report} />
                        <RevisionMeta revision={head} />
                        {canEdit ? (
                            <RevisionEditor
                                personal={personal}
                                busy={busy}
                                setBusy={setBusy}
                                key={current.id}
                                head={head}
                                path={path + '/' + current.id + '/revisions'}
                            />
                        ) : (
                            <RevisionContents revision={head} personal={personal} />
                        )}
                    </>
                ) : (
                    <p className="hint">还没有版本。{!readOnly && '先保存版本号，再按项目数据库上传插件包。'}</p>
                )}
            </section>
            {!creating && current && <RevisionHistory revisions={current.revisions} personal={personal} />}
        </>
    );
}
