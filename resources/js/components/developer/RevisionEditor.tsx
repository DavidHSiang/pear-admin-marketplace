import { Form } from '@inertiajs/react';
import { useRef, useState } from 'react';
import { drivers as databases } from '@/marketplace/catalog';
import { variants as drivers, type VariantKey as Driver } from '@/types/revision';
import type { Revision } from '@/types/revision';
import { focusError, Notice } from './DeveloperShell';
import { VariantSummary, ReturnReason } from './RevisionSummary';

type Upload = { driver: Driver; file: File };
type Props = { personal: boolean; head: Revision; path: string; busy: boolean; setBusy: (busy: boolean) => void };

function ReviewControl({ head, path, busy, setBusy, personal }: Props) {
    const retry = head.state === 'interrupted';
    if (!retry && (head.state !== 'ready' || !head.variants.length || !head.validation_report?.ok)) return null;
    const action = path + '/' + head.id + (retry ? '/retries' : '/submissions');
    return (
        <Form
            action={action}
            method="post"
            disableWhileProcessing
            className="review-control"
            options={{ preserveScroll: true }}
            onError={focusError}
            onStart={() => setBusy(true)}
            onFinish={() => setBusy(false)}
        >
            {({ errors, processing }) => (
                <>
                    <div>
                        <p>
                            {retry
                                ? '校验未完成，保留当前安装包重新校验。'
                                : personal
                                  ? '存入后仅自己可见，当前版本不可修改。'
                                  : '本次提交包含 ' +
                                    head.variants.map((item) => drivers[item.driver]).join('、') +
                                    '，待审核期间不可修改。'}
                        </p>
                        <Notice>{errors.revision_id}</Notice>
                    </div>
                    <button className="primary" type="submit" disabled={busy || processing}>
                        {retry ? '重试校验' : personal ? '存入个人库' : '提交审核'}
                    </button>
                </>
            )}
        </Form>
    );
}

export function RevisionEditor({ head, path, busy, setBusy, personal }: Props) {
    const theme = head.metadata.kind === 'theme';
    const driverKeys: Driver[] = theme ? ['universal'] : (Object.keys(databases) as Driver[]);
    const limit = theme ? 8 : 64;
    const maxSize = limit * 1024 * 1024;
    const [upload, setUpload] = useState<Upload>();
    const [feedback, setFeedback] = useState('');
    const [notes, setNotes] = useState('');
    const [changelog, setChangelog] = useState<string>();
    const [expectedId, setExpectedId] = useState<number>();
    const [removed, setRemoved] = useState<Driver[]>([]);

    const keep = head.variants
        .map((item) => item.driver)
        .filter((driver) => driver !== upload?.driver && !removed.includes(driver));
    const included = driverKeys.filter((driver) => keep.includes(driver) || driver === upload?.driver);
    const changed = !!upload || (changelog !== undefined && changelog !== head.changelog) || removed.length > 0;
    const conflict = changed && expectedId !== undefined && expectedId !== head.id;
    function touch() {
        if (!changed) setExpectedId(head.id);
    }
    function toggle(driver: Driver, checked: boolean) {
        if (!checked && !window.confirm('从本次修订移除 ' + drivers[driver] + ' 包？历史修订仍保留。')) return;
        touch();
        setRemoved(checked ? removed.filter((key) => key !== driver) : [...removed, driver]);
    }
    const inputs = useRef<Partial<Record<Driver, HTMLInputElement>>>({});

    function clearUpload() {
        for (const field of Object.values(inputs.current)) field.value = '';
        setUpload(undefined);
        setNotes('');
        setFeedback('');
    }

    function saved() {
        clearUpload();
        setChangelog(undefined);
        setExpectedId(undefined);
        setRemoved([]);
    }

    function choose(driver: Driver, field: HTMLInputElement) {
        const file = field.files?.[0];
        if (!file) return;
        if (!file.size || file.size > maxSize) {
            clearUpload();
            setFeedback(file.size ? '文件超过 ' + limit + ' MiB，请重新选择。' : '文件为空，请重新选择。');
            field.focus();
            return;
        }
        touch();
        for (const other of Object.values(inputs.current)) if (other !== field) other.value = '';
        setNotes('');
        setFeedback('');
        setUpload({ driver, file });
    }

    return (
        <>
            {!changed && (
                <ReviewControl
                    personal={personal}
                    key={head.id}
                    head={head}
                    path={path}
                    busy={busy}
                    setBusy={setBusy}
                />
            )}
            <Form
                action={path}
                method="post"
                className="revision-form field-stack"
                options={{ preserveScroll: true }}
                disableWhileProcessing
                onSuccess={saved}
                onError={focusError}
                onStart={() => {
                    setBusy(true);
                    setFeedback('');
                }}
                onFinish={() => setBusy(false)}
                onNetworkError={() => {
                    setFeedback('网络连接中断，请核对修订后重试。');
                    return false;
                }}
                onHttpException={(response) => {
                    if (response.status === 413) {
                        setFeedback('请求体积超限，请检查文件和适配说明后重试。');
                        return false;
                    }
                    if (response.status === 429) {
                        setFeedback('上传过于频繁，请稍后重试。');
                        return false;
                    }
                }}
                transform={() => ({
                    revision_id: changed ? (expectedId ?? head.id) : head.id,
                    changelog: changelog ?? head.changelog,
                    keep: keep.join(','),
                    ...(upload ? { driver: upload.driver, package: upload.file, notes } : {}),
                })}
            >
                {({ errors, processing, progress }) => (
                    <>
                        <div className="field">
                            <label htmlFor="changelog">更新说明</label>
                            <textarea
                                id="changelog"
                                name="changelog"
                                maxLength={10000}
                                rows={2}
                                value={changelog ?? head.changelog}
                                onChange={(event) => {
                                    touch();
                                    setChangelog(event.target.value);
                                }}
                                aria-invalid={!!errors.changelog}
                            />
                            <Notice>{errors.changelog}</Notice>
                        </div>
                        <div>
                            <h3>{theme ? '主题安装包' : '数据库安装包'}</h3>
                            <p className="hint">
                                {theme
                                    ? 'Theme API 1 · ZIP 最大 8 MiB'
                                    : '每次选择一个 ZIP，最大 64 MiB。上传后生成新修订并校验源码包。'}
                            </p>
                        </div>
                        <div className="variants">
                            {driverKeys.map((driver) => {
                                const current = head.variants.find((item) => item.driver === driver);
                                const selected = driver === upload?.driver;
                                const name = drivers[driver];
                                return (
                                    <div key={driver} className={'variant-row' + (selected ? ' selected' : '')}>
                                        <div className="variant-head">
                                            <strong>{name}</strong>
                                            <label className="file-button">
                                                {current ? '替换 ZIP' : '选择 ZIP'}
                                                <input
                                                    type="file"
                                                    accept=".zip,application/zip"
                                                    aria-label={theme ? '主题包' : name + ' 插件包'}
                                                    ref={(node) => {
                                                        if (node) inputs.current[driver] = node;
                                                        else delete inputs.current[driver];
                                                    }}
                                                    onChange={(event) => choose(driver, event.currentTarget)}
                                                />
                                            </label>
                                        </div>
                                        {current && (
                                            <>
                                                <VariantSummary item={current} />
                                                {selected ? (
                                                    <p className="hint">新包会替换本次修订中的 {name} 包。</p>
                                                ) : (
                                                    <label className="check-field">
                                                        <input
                                                            type="checkbox"
                                                            checked={keep.includes(driver)}
                                                            onChange={(event) => toggle(driver, event.target.checked)}
                                                        />
                                                        保留 {name} 包
                                                    </label>
                                                )}
                                            </>
                                        )}
                                        {selected && upload && (
                                            <>
                                                <div className="panel-heading">
                                                    <span>{upload.file.name}</span>
                                                    <button type="button" onClick={clearUpload}>
                                                        取消选择
                                                    </button>
                                                </div>
                                                <div className="field">
                                                    <label htmlFor="notes">
                                                        {theme ? '主题说明' : name + ' 适配说明'}
                                                    </label>
                                                    <textarea
                                                        id="notes"
                                                        name="notes"
                                                        maxLength={2000}
                                                        rows={2}
                                                        value={notes}
                                                        aria-invalid={!!errors.notes}
                                                        onChange={(event) => setNotes(event.target.value)}
                                                    />
                                                    <Notice>{errors.notes}</Notice>
                                                </div>
                                            </>
                                        )}
                                    </div>
                                );
                            })}
                        </div>
                        <p className="hint" aria-live="polite">
                            本次修订将包含
                            {included.length
                                ? ' ' + included.map((driver) => drivers[driver]).join('、')
                                : ' 0 个包，仅保存草稿'}
                            。
                        </p>
                        {conflict && (
                            <div className="conflict">
                                <Notice>修订已更新。请先核对新内容，已保留你输入的文本。</Notice>
                                <p className="long-copy">最新更新说明　{head.changelog || '无'}</p>
                                <button
                                    type="button"
                                    className="secondary"
                                    onClick={() => {
                                        setExpectedId(head.id);
                                        setRemoved([]);
                                    }}
                                >
                                    已核对，基于最新修订继续
                                </button>
                            </div>
                        )}
                        <Notice>
                            {feedback || errors.package || errors.driver || errors.keep || errors.revision_id}
                        </Notice>
                        {processing && (
                            <p role="status">
                                {!upload
                                    ? '正在保存修订…'
                                    : progress?.percentage === 100
                                      ? '已传输，正在保存修订…'
                                      : '正在上传 ' + (progress?.percentage ?? 0) + '%'}
                            </p>
                        )}
                        <ReturnReason reason={head.return_reason} />
                        <div className="actions">
                            <button
                                className={changed || head.state === 'returned' ? 'primary' : 'secondary'}
                                type="submit"
                                disabled={busy || processing || conflict}
                            >
                                {upload ? '上传并校验' : included.length ? '新建修订' : '保存草稿'}
                            </button>
                        </div>
                    </>
                )}
            </Form>
        </>
    );
}
