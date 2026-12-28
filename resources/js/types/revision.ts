import { drivers, type Category } from '@/marketplace/catalog';

export const themeTargets = { frontend: '前台主题', admin: '后台主题', both: '全站主题' } as const;
export type ThemeTarget = keyof typeof themeTargets;

export const variants = { ...drivers, universal: '通用主题' } as const;
export type VariantKey = keyof typeof variants;

export const states = {
    draft: '草稿',
    pending: '待校验',
    invalid: '校验失败',
    interrupted: '校验中断',
    ready: '可送审',
    submitted: '待审核',
    returned: '已退回',
    published: '已发布',
    superseded: '已替换',
} as const;

export type Variant = { driver: VariantKey; size: number; sha256: string; notes: string };
export type Issue = { field: string; reason: string };
export type Report = { ok: boolean; issues: Issue[]; variants: { driver: VariantKey; ok: boolean; issues: Issue[] }[] };

export type Revision = {
    target?: ThemeTarget;
    id: number;
    version_id: number;
    revision_no: number;
    parent_revision_id: number | null;
    author_id: number;
    metadata: {
        kind?: 'theme';
        id: string;
        name: string;
        category: Category;
        description: string;
        required: string[];
        optional: string[];
        default_enabled: boolean;
    };
    changelog: string;
    variant_set_sha256: string;
    state: keyof typeof states;
    validation_snapshot_id: number | null;
    validation_report: Report | null;
    submitted_by: number | null;
    submitted_at: string | null;
    return_reason: string | null;
    created_at: string;
    variants: Variant[];
};
export type Version = {
    id: number;
    version: string;
    head_revision_id: number | null;
    published_revision_id: number | null;
    revisions: Revision[];
};
