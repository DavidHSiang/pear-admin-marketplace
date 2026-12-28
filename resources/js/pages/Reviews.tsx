import { Form, Link } from '@inertiajs/react';
import { useState } from 'react';
import { DeveloperShell, Logout, Notice, focusError } from '@/components/developer/DeveloperShell';
import { PortalHeader, type PortalUser } from '@/components/developer/PortalHeader';
import { Digest, VariantSummary, ThemePreview } from '@/components/developer/RevisionSummary';
import { ValidationReport } from '@/components/developer/ValidationReport';
import { Icon, PluginIcon } from '@/components/marketplace/Icons';
import { categories, formatSize, type Plugin, type Package } from '@/marketplace/catalog';
import { accessLabel, type PluginAccess } from '@/marketplace/access';
import {
    variants as drivers,
    themeTargets,
    type ThemeTarget,
    type VariantKey as Driver,
    type Revision,
} from '@/types/revision';
import '../../css/reviews.css';

type ReviewItem = PluginAccess & {
    kind: 'theme' | 'plugin';
    target?: ThemeTarget;
    previous_target?: ThemeTarget;
    id: number;
    revision_no: number;
    version_id: number;
    version: string;
    plugin_key: string;
    name: string;
    author: string;
    submitted_at: string;
    drivers: Driver[];
};
type ReviewDetail = ReviewItem & {
    revision: Revision;
    current: (Plugin & { downloads: Partial<Record<Driver, Package>> }) | null;
    preview: { generation: number; catalog_sha256: string | null; count: number; bytes: number; issues: string[] };
};
type ReviewsProps = { user: PortalUser; status: string | null; queue: ReviewItem[]; detail: ReviewDetail | null };

function Submitted({ at }: { at: string }) {
    return (
        <time dateTime={at}>{new Date(at).toLocaleString('zh-CN', { dateStyle: 'medium', timeStyle: 'short' })}</time>
    );
}

function Queue({ items }: { items: ReviewItem[] }) {
    return (
        <>
            <div className="portal-title">
                <h1>审核队列</h1>
                <p className="hint">{items.length} 份待审核的修订</p>
            </div>
            {items.length > 0 ? (
                <section className="dev-panel review-queue" aria-label="待审核">
                    <div aria-hidden="true">
                        <span>插件</span>
                        <span>版本</span>
                        <span>作者</span>
                        <span>安装包</span>
                        <span>送审时间</span>
                    </div>
                    {items.map((item) => (
                        <Link href={'/reviews/' + item.id} key={item.id}>
                            <span className="review-name">
                                <strong>{item.name}</strong>
                                <code>{item.plugin_key}</code>
                                <small>{accessLabel(item)}</small>
                            </span>
                            <span className="review-version">
                                {item.version}
                                <small>修订 {item.revision_no}</small>
                            </span>
                            <span>{item.author}</span>
                            <span>
                                {item.target
                                    ? themeTargets[item.target]
                                    : item.drivers.map((driver) => drivers[driver]).join('、')}
                            </span>
                            <Submitted at={item.submitted_at} />
                            <Icon name="right" />
                        </Link>
                    ))}
                </section>
            ) : (
                <div className="dev-panel portal-empty">
                    <strong>暂无待审修订</strong>有新提交时，会显示在这里。
                </div>
            )}
        </>
    );
}

function Changes({ item }: { item: ReviewDetail }) {
    const live = item.current;
    const draft = item.revision.metadata;
    const deps = (keys: string[]) => keys.join(' → ') || '无';
    const enabled = (value: boolean) => (value ? '是' : '否');
    const rows = [
        ['版本号', live?.version, item.version],
        ['名称', live?.name, draft.name],
        ...(item.kind === 'theme'
            ? [
                  [
                      '适用范围',
                      item.previous_target && themeTargets[item.previous_target],
                      item.target && themeTargets[item.target],
                  ],
              ]
            : [
                  ['分类', live && categories[live.category], categories[draft.category]],
                  ['默认启用', live && enabled(live.default_enabled), enabled(draft.default_enabled)],
                  ['必需依赖', live && deps(live.required), deps(draft.required)],
                  ['可选依赖', live && deps(live.optional), deps(draft.optional)],
              ]),
        ['插件介绍', live?.description, draft.description],
    ];
    return (
        <section className="dev-panel">
            <h2>{live ? '版本变更' : '首次发布'}</h2>
            <p className="long-copy">{item.revision.changelog || '未填写更新说明'}</p>
            {live ? (
                <div className="change-table">
                    <div aria-hidden="true">
                        <span>资料</span>
                        <span>线上版本</span>
                        <span>送审版本</span>
                    </div>
                    {rows.map(([label, previous, next]) => (
                        <div key={label}>
                            <strong>{label}</strong>
                            <span>
                                <span className="sr-only">线上版本</span>
                                {previous || '无'}
                            </span>
                            <span className={previous !== next ? 'changed' : ''}>
                                <span className="sr-only">送审版本</span>
                                {previous !== next && <b>更新</b>}
                                {next || '无'}
                            </span>
                        </div>
                    ))}
                </div>
            ) : (
                <dl className="plugin-facts">
                    {rows.map(([label, , value]) => (
                        <div key={label}>
                            <dt>{label}</dt>
                            <dd>{value || '无'}</dd>
                        </div>
                    ))}
                </dl>
            )}
        </section>
    );
}

function Packages({ item }: { item: ReviewDetail }) {
    const { current, revision } = item;
    return (
        <section className="dev-panel review-packages">
            <h2>{item.target ? themeTargets[item.target] + '安装包' : '数据库安装包'}</h2>
            {item.kind === 'theme' && <ThemePreview id={item.id} name={item.name} />}
            <Digest value={revision.variant_set_sha256} label="整组 SHA-256" />
            {(Object.keys(drivers) as Driver[]).map((driver) => {
                const previous = current?.downloads[driver];
                const next = revision.variants.find((variant) => variant.driver === driver);
                if (!previous && !next) return null;
                const change = !previous
                    ? '新增'
                    : !next
                      ? '移除'
                      : previous.sha256 === next.sha256
                        ? '未变更'
                        : '替换';
                return (
                    <div key={driver}>
                        <h3>
                            {drivers[driver]}
                            <span>{change}</span>
                        </h3>
                        {next && <VariantSummary item={next} />}
                        {previous && previous.sha256 !== next?.sha256 && (
                            <Digest label="线上 SHA-256" value={previous.sha256} />
                        )}
                    </div>
                );
            })}
        </section>
    );
}

function Publication({ item }: { item: ReviewDetail }) {
    const [confirming, setConfirming] = useState(false);
    const { preview, revision } = item;
    const digest = preview.catalog_sha256;
    const path = '/reviews/' + item.id;
    function confirm() {
        setConfirming(true);
        requestAnimationFrame(() => document.getElementById('confirm-publication')?.focus());
    }
    if (preview.issues.length || !digest || !revision.validation_report?.ok) {
        return (
            <div className="preview">
                <Notice>当前预览无法发布。</Notice>
                <ul>
                    {preview.issues.map((issue, index) => (
                        <li key={index}>{issue}</li>
                    ))}
                </ul>
                <Link href={path}>重新预览</Link>
            </div>
        );
    }
    return (
        <div className="preview">
            {item.kind === 'theme' && item.access === 'free' ? (
                <p>上架期间可从主题市场下载。</p>
            ) : item.access === 'free' ? (
                <p>
                    发布后目录 · {preview.count} 个插件 · {formatSize(preview.bytes)}
                </p>
            ) : (
                <p>上架后展示售价，暂未开放购买。</p>
            )}
            <Digest
                value={digest}
                label={item.kind !== 'theme' && item.access === 'free' ? '目录 SHA-256' : '审核摘要 SHA-256'}
            />
            {confirming ? (
                <Form
                    action={path + '/publications'}
                    method="post"
                    disableWhileProcessing
                    onError={focusError}
                    options={{ preserveScroll: true }}
                    transform={() => ({
                        generation: preview.generation,
                        variant_set_sha256: revision.variant_set_sha256,
                        catalog_sha256: digest,
                    })}
                >
                    {({ errors, processing }) =>
                        errors.preview ? (
                            <>
                                <Notice>{errors.preview}</Notice>
                                <Link href={path}>重新预览</Link>
                            </>
                        ) : (
                            <>
                                <p>
                                    发布{' '}
                                    <strong>
                                        {item.name} {item.version}
                                    </strong>
                                    （修订 {item.revision_no}）后，
                                    {item.access === 'free'
                                        ? '市场将立即提供 ' +
                                          item.drivers.map((driver) => drivers[driver]).join('、') +
                                          ' 下载。'
                                        : '上架期间仅展示商品信息和售价，不开放购买。'}
                                </p>
                                <div className="actions">
                                    <button
                                        type="submit"
                                        id="confirm-publication"
                                        className="primary"
                                        disabled={processing}
                                    >
                                        确认发布
                                    </button>
                                    <button type="button" onClick={() => setConfirming(false)}>
                                        取消
                                    </button>
                                </div>
                            </>
                        )
                    }
                </Form>
            ) : (
                <button type="button" className="primary" onClick={confirm}>
                    通过并发布
                </button>
            )}
        </div>
    );
}

function ReturnForm({ item }: { item: ReviewDetail }) {
    return (
        <section className="dev-panel">
            <h2>退回修改</h2>
            <Form
                method="post"
                action={'/reviews/' + item.id + '/returns'}
                onError={focusError}
                disableWhileProcessing
                options={{ preserveScroll: true }}
                className="field-stack"
            >
                {({ errors, processing }) => (
                    <>
                        <div className="field">
                            <label htmlFor="reason">退回原因</label>
                            <textarea
                                name="reason"
                                id="reason"
                                required
                                maxLength={2000}
                                rows={4}
                                aria-invalid={!!errors.reason}
                                aria-describedby="reason-hint"
                            />
                            <small id="reason-hint">请说明需要修改的内容，作者可在修订历史中查看。</small>
                            <Notice>{errors.reason}</Notice>
                        </div>
                        <Notice>{errors.preview}</Notice>
                        <button type="submit" className="danger" disabled={processing}>
                            确认退回
                        </button>
                    </>
                )}
            </Form>
        </section>
    );
}

function Review({ item }: { item: ReviewDetail }) {
    const revision = item.revision;
    return (
        <>
            <Link className="review-back" href="/reviews">
                <Icon name="right" />
                返回审核队列
            </Link>
            <div className="portal-title review-title">
                <PluginIcon plugin={revision.metadata} />
                <div>
                    <h1>
                        {item.name} · {item.version}
                    </h1>
                    <p className="hint">
                        {item.plugin_key} · {accessLabel(item)} · 修订 {item.revision_no} · 作者 {item.author} · 送审人
                        #{revision.submitted_by} · <Submitted at={item.submitted_at} />
                    </p>
                </div>
            </div>
            <div className="review-detail">
                <div className="portal-stack">
                    <Changes item={item} />
                    <Packages item={item} />
                </div>
                <div className="portal-stack">
                    <section className="dev-panel">
                        <h2>检查结果</h2>
                        <p>{revision.validation_report?.ok ? '已通过安装包校验' : '未通过安装包校验'}</p>
                        <ValidationReport report={revision.validation_report} />
                        <Publication item={item} />
                    </section>
                    <ReturnForm item={item} />
                </div>
            </div>
        </>
    );
}

export default function Reviews({ user, status, queue, detail }: ReviewsProps) {
    return (
        <DeveloperShell title={detail ? '审核 · ' + detail.name : '审核队列'} status={status} actions={<Logout />}>
            <PortalHeader user={user} current="reviews" />
            {detail ? <Review item={detail} key={detail.id} /> : <Queue items={queue} />}
        </DeveloperShell>
    );
}
