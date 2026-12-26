import { Form } from '@inertiajs/react';
import { useRef, useState } from 'react';
import { drivers, type Driver } from '@/marketplace/catalog';
import type { Revision } from '@/types/revision';
import { focusError, Notice } from './DeveloperShell';
import { VariantSummary } from './RevisionSummary';

const driverKeys = Object.keys(drivers) as Driver[];
const maxSize = 64 * 1024 * 1024;
type Upload = { driver: Driver; file: File };
type Props = { head: Revision; path: string };

export function RevisionEditor({ head, path }: Props) {
    const [upload, setUpload] = useState<Upload>();
    const [feedback, setFeedback] = useState('');
    const [notes, setNotes] = useState('');
    const [changelog, setChangelog] = useState(head.changelog);
    const inputs = useRef<Partial<Record<Driver, HTMLInputElement>>>({});

    function clearUpload() {
        for (const field of Object.values(inputs.current)) field.value = '';
        setUpload(undefined);
        setNotes('');
        setFeedback('');
    }

    function choose(driver: Driver, field: HTMLInputElement) {
        const file = field.files?.[0];
        if (!file) return;
        clearUpload();
        if (!file.size || file.size > maxSize) {
            setFeedback(file.size ? '文件超过 64 MiB，请重新选择。' : '文件为空，请重新选择。');
            field.focus();
            return;
        }
        setUpload({ driver, file });
    }

    return (
        <Form
            action={path}
            method="post"
            className="revision-form field-stack"
            options={{ preserveScroll: true }}
            disableWhileProcessing
            onSuccess={clearUpload}
            onError={focusError}
            onHttpException={(response) => {
                if (response.status === 413) {
                    setFeedback('请求体积超限，请检查文件和适配说明后重试。');
                    return false;
                }
            }}
            transform={() => ({
                revision_id: head.id,
                changelog,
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
                            value={changelog}
                            onChange={(event) => setChangelog(event.target.value)}
                            aria-invalid={!!errors.changelog}
                        />
                        <Notice>{errors.changelog}</Notice>
                    </div>
                    <div>
                        <h3>数据库安装包</h3>
                        <p className="hint">每次选择一个 ZIP，最大 64 MiB。上传后生成新修订并校验源码包。</p>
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
                                                aria-label={name + ' 插件包'}
                                                ref={(node) => {
                                                    if (node) inputs.current[driver] = node;
                                                    else delete inputs.current[driver];
                                                }}
                                                onChange={(event) => choose(driver, event.currentTarget)}
                                            />
                                        </label>
                                    </div>
                                    {current && <VariantSummary item={current} />}
                                    {selected && upload && (
                                        <>
                                            <div className="panel-heading">
                                                <span>{upload.file.name}</span>
                                                <button type="button" onClick={clearUpload}>
                                                    取消选择
                                                </button>
                                            </div>
                                            <div className="field">
                                                <label htmlFor="notes">{name} 适配说明</label>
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
                    <Notice>{feedback || errors.package || errors.driver || errors.revision_id}</Notice>
                    {processing && (
                        <p role="status">
                            {progress?.percentage === 100
                                ? '已传输，正在保存修订…'
                                : '正在上传 ' + (progress?.percentage ?? 0) + '%'}
                        </p>
                    )}
                    <div className="actions">
                        <button className="primary" type="submit" disabled={!upload || processing}>
                            上传并校验
                        </button>
                    </div>
                </>
            )}
        </Form>
    );
}
