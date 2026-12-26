import { Form, Link } from '@inertiajs/react';
import { DeveloperShell, focusError, Logout, Notice } from '@/components/developer/DeveloperShell';

type AccountProps = {
    mode: 'login' | 'register' | 'verify' | 'verified';
    email: string | null;
    status: string | null;
};

const titles = { login: '登录开发者中心', register: '注册开发者账号', verify: '验证邮箱', verified: '开发者中心' };

export default function Account({ mode, email, status }: AccountProps) {
    const register = mode === 'register';
    const title = titles[mode];
    return (
        <DeveloperShell title={title}>
            <section className="dev-panel account">
                {mode === 'verify' && (
                    <svg
                        aria-hidden="true"
                        width="48"
                        height="48"
                        viewBox="0 0 48 48"
                        stroke="currentColor"
                        strokeWidth="2.5"
                        strokeLinejoin="round"
                        fill="none"
                    >
                        <rect x="4" y="10" rx="4" width="40" height="28" fill="#dff2e9" />
                        <path d="m5 12 19 14 19-14M6 36l13-13m23 13L29 23" />
                    </svg>
                )}
                <h1>{title}</h1>
                {status && (
                    <p role="status" className="status-note">
                        {status}
                    </p>
                )}
                {mode === 'login' || register ? (
                    <>
                        <Form
                            key={mode}
                            method="post"
                            action={register ? '/register' : '/login'}
                            className="field-stack"
                            resetOnError={register ? ['password', 'password_confirmation'] : ['password']}
                            onError={focusError}
                        >
                            {({ errors, processing }) => (
                                <>
                                    {register && (
                                        <div className="field">
                                            <label htmlFor="name">姓名</label>
                                            <input
                                                id="name"
                                                name="name"
                                                autoComplete="name"
                                                required
                                                aria-invalid={!!errors.name}
                                            />
                                            <Notice>{errors.name}</Notice>
                                        </div>
                                    )}
                                    <div className="field">
                                        <label htmlFor="email">邮箱</label>
                                        <input
                                            id="email"
                                            name="email"
                                            type="email"
                                            autoComplete="email"
                                            required
                                            defaultValue={email ?? ''}
                                            aria-invalid={!!errors.email}
                                        />
                                        <Notice>{errors.email}</Notice>
                                    </div>
                                    <div className="field">
                                        <label htmlFor="password">密码</label>
                                        <input
                                            id="password"
                                            name="password"
                                            type="password"
                                            autoComplete={register ? 'new-password' : 'current-password'}
                                            required
                                            aria-invalid={!!errors.password}
                                        />
                                        <Notice>{errors.password}</Notice>
                                    </div>
                                    {register && (
                                        <div className="field">
                                            <label htmlFor="confirmation">确认密码</label>
                                            <input
                                                id="confirmation"
                                                type="password"
                                                name="password_confirmation"
                                                autoComplete="new-password"
                                                required
                                                aria-invalid={!!errors.password_confirmation}
                                            />
                                            <Notice>{errors.password_confirmation}</Notice>
                                        </div>
                                    )}
                                    <Notice>{errors.auth ?? errors.login}</Notice>
                                    <button type="submit" className="primary" disabled={processing}>
                                        {register ? '注册' : '登录'}
                                    </button>
                                </>
                            )}
                        </Form>
                        <div className="account-switch">
                            {register ? '已有账号？' : '还没有账号？'}
                            <Link href={register ? '/login' : '/register'}>{register ? '登录' : '注册'}</Link>
                        </div>
                    </>
                ) : (
                    <>
                        {mode === 'verify' ? (
                            <>
                                <p>
                                    请打开 <strong>{email}</strong> 收到的验证邮件，点击链接完成验证。
                                </p>
                                <Form method="post" action="/verify-email" className="field-stack">
                                    {({ processing, errors }) => (
                                        <>
                                            <Notice>{errors.email ?? errors.verification}</Notice>
                                            <button className="primary" type="submit" disabled={processing}>
                                                重发邮件
                                            </button>
                                        </>
                                    )}
                                </Form>
                            </>
                        ) : (
                            <p>已验证邮箱 {email}</p>
                        )}
                        <Logout />
                    </>
                )}
            </section>
        </DeveloperShell>
    );
}
