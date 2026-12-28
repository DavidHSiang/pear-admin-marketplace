import { categories, formatSize } from '@/marketplace/catalog';
import { variants as drivers, states, themeTargets, type Revision, type Variant } from '@/types/revision';

import { Icon } from '@/components/marketplace/Icons';
import { ValidationReport } from './ValidationReport';

const dates = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'short' });

function when(timestamp: string) {
    const date = new Date(timestamp);
    return Number.isNaN(date.getTime()) ? timestamp : dates.format(date);
}

export function Digest({ value, label = 'SHA-256' }: { value: string; label?: string }) {
    return (
        <details className="digest">
            <summary>
                {label} · {value.slice(0, 8)}…{value.slice(-8)}
            </summary>
            <code>{value}</code>
        </details>
    );
}

export function VariantSummary({ item }: { item: Variant }) {
    return (
        <div className="variant-summary">
            <span>
                {formatSize(item.size)}（{item.size} 字节）
            </span>
            <Digest value={item.sha256} />
            {item.notes && <p className="long-copy">{item.notes}</p>}
        </div>
    );
}

export function ThemePreview({ id, name }: { id: number; name: string }) {
    return (
        <img
            className="theme-preview"
            loading="lazy"
            alt={name + ' 主题预览'}
            src={'/developer/theme-previews/' + id}
        />
    );
}

export function RevisionMeta({ revision }: { revision: Revision }) {
    const { metadata } = revision;
    if (metadata.kind === 'theme')
        return (
            <>
                {revision.validation_report?.ok && <ThemePreview id={revision.id} name={metadata.name} />}
                <details className="revision-meta">
                    <summary>{revision.target ? themeTargets[revision.target] : '主题'} · 修订资料</summary>
                    <p>
                        {metadata.name} · {metadata.id} · Theme API 1
                    </p>
                    <p className="long-copy">{metadata.description}</p>
                </details>
            </>
        );
    return (
        <details className="revision-meta">
            <summary>本次修订的插件资料</summary>
            <p>
                {metadata.name} · {metadata.id} · {categories[metadata.category]}
            </p>
            <p className="long-copy">{metadata.description}</p>
            <dl className="plugin-facts">
                <div>
                    <dt>默认启用</dt>
                    <dd>{metadata.default_enabled ? '是' : '否'}</dd>
                </div>
                <div>
                    <dt>创建时间</dt>
                    <dd>{when(revision.created_at)}</dd>
                </div>
                <div>
                    <dt>必需依赖</dt>
                    <dd>{metadata.required.join(' → ') || '无'}</dd>
                </div>
                <div>
                    <dt>可选依赖</dt>
                    <dd>{metadata.optional.join(' → ') || '无'}</dd>
                </div>
            </dl>
        </details>
    );
}

export function Submission({ revision }: { revision: Revision }) {
    if (!revision.submitted_at) return null;
    return (
        <p className="hint">
            送审人 #{revision.submitted_by}　提交于{' '}
            <time dateTime={revision.submitted_at}>{when(revision.submitted_at)}</time>
        </p>
    );
}

export function ReturnReason({ reason }: { reason: string | null }) {
    if (!reason) return null;
    return (
        <details className="return-reason" open>
            <summary>
                <Icon name="warn" />
                退回意见
            </summary>
            <p>{reason}</p>
        </details>
    );
}

export function revisionLabel(revision: Revision, personal: boolean) {
    if (personal && revision.state === 'published') return '已存入个人库';
    if (personal && revision.state === 'ready') return '可存入个人库';
    return states[revision.state];
}

export function RevisionContents({ revision, personal }: { revision: Revision; personal: boolean }) {
    return (
        <div className="history-body">
            <p className="long-copy">{revision.changelog || '未填写更新说明'}</p>
            {!personal && <Submission revision={revision} />}
            <Digest label="整组 SHA-256" value={revision.variant_set_sha256} />
            {revision.variants.map((item) => (
                <div key={item.driver}>
                    <h3>{drivers[item.driver]}</h3>
                    <VariantSummary item={item} />
                </div>
            ))}
        </div>
    );
}

export function RevisionHistory({ revisions, personal }: { revisions: Revision[]; personal: boolean }) {
    return (
        <section className="dev-panel revision-history">
            <h2>修订历史</h2>
            {revisions.map((revision) => (
                <details key={revision.id}>
                    <summary>
                        修订 {revision.revision_no} · {revisionLabel(revision, personal)} · {when(revision.created_at)}
                        <span>{revision.variants.map((item) => drivers[item.driver]).join('、') || '暂无安装包'}</span>
                    </summary>
                    <RevisionMeta revision={revision} />
                    <ValidationReport report={revision.validation_report} />
                    <ReturnReason reason={revision.return_reason} />
                    <RevisionContents revision={revision} personal={personal} />
                </details>
            ))}
        </section>
    );
}
