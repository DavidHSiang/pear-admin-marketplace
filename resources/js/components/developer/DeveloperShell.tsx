import { Form, Head, usePage } from '@inertiajs/react';
import type { ReactNode } from 'react';
import { Icon, Pear } from '@/components/marketplace/Icons';
import '../../../css/developer.css';

export function focusError() {
    requestAnimationFrame(() =>
        document
            .querySelector<HTMLElement>('.developer [aria-invalid="true"],.developer [role="alert"][tabindex]')
            ?.focus(),
    );
}

export function Notice({ children }: { children: ReactNode }) {
    return children ? (
        <p role="alert" tabIndex={-1} className="form-error">
            <Icon name="warn" />
            {children}
        </p>
    ) : null;
}

export function Logout() {
    return (
        <Form method="post" action="/logout" options={{ replace: true }}>
            {({ processing }) => (
                <button type="submit" disabled={processing}>
                    退出登录
                </button>
            )}
        </Form>
    );
}

type ShellProps = { title: string; children: ReactNode; actions?: ReactNode; status?: string | null };

export function DeveloperShell({ title, children, actions, status }: ShellProps) {
    const { marketUrl } = usePage<{ marketUrl: string }>().props;
    return (
        <div className="market developer">
            <Head title={title + ' · Pear Admin'} />
            <header className="market-nav">
                <div className="market-width">
                    <a className="brand" href="/">
                        <Pear />
                        Pear Admin
                    </a>
                    <nav aria-label="开发者导航">
                        <a href={marketUrl}>插件市场</a>
                        {actions}
                    </nav>
                </div>
            </header>
            <main className="market-width">
                {status && (
                    <p className="status-note" role="status">
                        {status}
                    </p>
                )}
                {children}
            </main>
        </div>
    );
}
