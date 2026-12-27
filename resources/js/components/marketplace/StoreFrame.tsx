import { useEffect, useRef, useState, type ReactNode } from 'react';
import { drivers, isDriver, type Driver } from '@/marketplace/catalog';
import navigation from '@/marketplace/navigation.json';
import { Pear } from './Icons';
import '../../../css/store.css';

function Brand() {
    return (
        <a href="/" className="store-brand" aria-label={navigation.brand}>
            <Pear />
            Pear Admin <span>Laravel</span>
        </a>
    );
}

function Header() {
    const [open, setOpen] = useState(false);
    const menu = useRef<HTMLButtonElement>(null);

    useEffect(() => {
        if (!open) return;
        function close(event: Event) {
            if (event.target instanceof Element && !event.target.closest('#menu, #nav')) setOpen(false);
        }
        function escape(event: KeyboardEvent) {
            if (event.key === 'Escape') {
                setOpen(false);
                menu.current?.focus();
            }
        }
        document.addEventListener('keydown', escape);
        document.addEventListener('click', close);
        document.addEventListener('focusin', close);
        return () => {
            document.removeEventListener('keydown', escape);
            document.removeEventListener('click', close);
            document.removeEventListener('focusin', close);
        };
    }, [open]);

    return (
        <header className="store-mast">
            <div className="wrap bar">
                <Brand />
                <button
                    ref={menu}
                    id="menu"
                    aria-label="导航菜单"
                    aria-controls="nav"
                    aria-expanded={open}
                    onClick={() => setOpen(!open)}
                >
                    <svg
                        viewBox="0 0 24 24"
                        width="22"
                        height="22"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth="2"
                        aria-hidden="true"
                    >
                        <path d="M2 6H22M2 12H22M2 18H22" />
                    </svg>
                </button>
                <nav id="nav" aria-label="主导航">
                    {navigation.links.map(({ title, href }) => (
                        <a key={href} href={href} aria-current={href === '/store' ? 'page' : undefined}>
                            {title}
                            {href.startsWith('https:') && <span aria-hidden="true"> ↗</span>}
                        </a>
                    ))}
                </nav>
                <a className="primary" href={navigation.action.href}>
                    {navigation.action.title}
                </a>
            </div>
        </header>
    );
}

export function StoreFrame({ children, standalone }: { children: ReactNode; standalone?: boolean }) {
    return (
        <div className="store">
            <a
                className="skip"
                href="#main"
                onClick={(event) => {
                    event.preventDefault();
                    document.getElementById('main')?.focus();
                }}
            >
                跳到正文
            </a>
            {standalone ? (
                <header className="store-mast">
                    <div className="wrap bar">
                        <a className="store-brand" href="/marketplace/index.html">
                            <Pear />
                            Pear Admin
                        </a>
                        <a href="/developer">开发者中心</a>
                    </div>
                </header>
            ) : (
                <Header />
            )}
            <main id="main" tabIndex={-1}>
                {children}
            </main>
            {!standalone && (
                <footer>
                    <div className="wrap">
                        <Brand />
                        <a href="/docs/plugins/">安装插件</a>
                        <a href="/docs/connect/">接入市场</a>
                        <a href="/marketplace/index.html#connect">接入后台</a>
                        <a href="/developer">开发者中心</a>
                    </div>
                </footer>
            )}
        </div>
    );
}

export function Database({ db, update }: { db: Driver; update: (change: { db: Driver }) => void }) {
    return (
        <select
            name="db"
            value={db}
            aria-label="项目数据库"
            onChange={({ target }) => {
                if (isDriver(target.value)) update({ db: target.value });
            }}
        >
            {Object.entries(drivers).map(([key, name]) => (
                <option key={key} value={key}>
                    {name}
                </option>
            ))}
        </select>
    );
}
