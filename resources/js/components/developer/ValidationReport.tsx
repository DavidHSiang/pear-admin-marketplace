import { variants as drivers } from '@/types/revision';
import type { Issue, Report } from '@/types/revision';
import { Notice } from './DeveloperShell';

const fields: Record<string, string> = {
    id: '插件 ID',
    name: '插件名称',
    version: '版本号',
    description: '插件介绍',
    category: '分类',
    required: '必需依赖',
    optional: '可选依赖',
    default_enabled: '默认启用',
    package: '安装包',
    size: '文件大小',
    sha256: 'SHA-256',
    variant_set_sha256: '整组 SHA-256',
    catalog: '插件目录',
    worker: '校验服务',
};

function Issues({ issues }: { issues: Issue[] }) {
    return (
        <ul>
            {issues.map(({ field, reason }, index) => (
                <li key={index}>
                    <strong>{fields[field] ?? field}</strong> · {reason}
                </li>
            ))}
        </ul>
    );
}

export function ValidationReport({ report }: { report: Report | null }) {
    if (!report) return null;
    return (
        <details className="validation-report" open={!report.ok}>
            <summary>校验报告</summary>
            {!report.ok && !report.issues.some((issue) => issue.field === 'worker') && (
                <Notice>请修正以下问题后创建新修订。</Notice>
            )}
            <Issues issues={report.issues} />
            {report.variants.map(({ driver, ok, issues }) => (
                <div key={driver}>
                    <h3>
                        {drivers[driver]} · {ok ? '通过' : '未通过'}
                    </h3>
                    <Issues issues={issues} />
                </div>
            ))}
        </details>
    );
}
