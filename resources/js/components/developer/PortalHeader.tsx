import { Link } from '@inertiajs/react';
import '../../../css/portal.css';

const roles = { developer: '开发者', reviewer: '审核人', operator: '运营', official: '官方发布者' };
export type PortalUser = { id: number; name: string; email: string; role: keyof typeof roles; show_library: boolean };
type Area = 'developer' | 'developer/library' | 'reviews' | 'operations' | 'statistics';

export function PortalHeader({ user, current }: { user: PortalUser; current: Area }) {
    const link = (area: Area, label: string) => (
        <Link href={'/' + area} aria-current={current === area ? 'page' : undefined}>
            {label}
        </Link>
    );
    return (
        <div className="portal-header">
            <nav aria-label="工作区">
                {link('developer', '开发者中心')}
                {user.show_library && link('developer/library', '个人插件库')}
                {user.role === 'reviewer' && link('reviews', '审核队列')}
                {user.role === 'operator' && link('operations', '运营中心')}
                {link('statistics', '下载统计')}
            </nav>
            <span>
                {user.name} · {roles[user.role]}
            </span>
        </div>
    );
}
