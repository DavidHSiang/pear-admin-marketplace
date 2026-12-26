import type { Plugin } from '@/marketplace/catalog';

export function Pear() {
    return (
        <svg aria-hidden="true" width="36" height="36" viewBox="0 0 36 36">
            <path fill="#7DBB56" d="M18 9C18 3.4 22.7 1 30 1c-.7 5.5-4.6 9.6-12 8Z" />
            <path
                fill="#116650"
                d="M14 6c-3 0-4.5 3.4-5.3 6.2C7 17.8 2.6 19 2.6 25a9 9 0 0 0 9.2 9c8.4 0 11.7-12.2 7.4-23C18 7.8 16.4 6 14 6Z"
            />
            <path
                fill="#25A27A"
                d="M21.5 11.5C25 18 33 18.5 33 25.4c0 5.7-4.8 9.2-10.9 8.6l-5.4-.4c4.6-3.6 7.5-13 4.8-22.1Z"
            />
            <path
                d="M10.4 11.4c1.1-2.8.5-6.7-2.7-8.7"
                transform="translate(4 0)"
                fill="none"
                stroke="#116650"
                strokeLinecap="round"
                strokeWidth="2.5"
            />
        </svg>
    );
}

const lines = {
    lock: 'M7 10V7a5 5 0 0 1 10 0v3M5 10h14v11H5Zm7 4v3',
    copy: 'M9 6V3h12v13h-3M3 8h12v13H3Z',
    book: 'M12 6Q7 3 2 4v15q5-1 10 2 5-3 10-2V4Q17 3 12 6v15',
    plug: 'm15 2-4 4m11 3-4 4M8 5l11 11M10 7l-4 4a5 5 0 0 0 7 7l4-4M3 21l4-4',
    search: 'M16 16l5 5M18 10.5a7.5 7.5 0 1 0-15 0 7.5 7.5 0 0 0 15 0Z',
    database: 'M4 6v12c0 4 16 4 16 0V6M4 6c0-4 16-4 16 0S4 10 4 6Zm0 6c0 4 16 4 16 0',
    down: 'm6 9 6 6 6-6',
    right: 'm9 6 6 6-6 6',
    download: 'M12 3v12m-5-5 5 5 5-5M4 15v4q0 2 2 2h12q2 0 2-2v-4',
    reset: 'M4 4v6h6M4 10a8.5 8.5 0 1 1 .5 6',
    warn: 'M12 8v5m0 3v.1M3 12a9 9 0 1 1 18 0 9 9 0 1 1-18 0',
};

export function Icon({ name }: { name: keyof typeof lines }) {
    return (
        <svg
            aria-hidden="true"
            width="20"
            height="20"
            viewBox="0 0 24 24"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinejoin="round"
            strokeLinecap="round"
            fill="none"
        >
            <path d={lines[name]} />
        </svg>
    );
}

const drawings = {
    dept: (
        <>
            <path d="M12 7v5M5 16v-4h14v4" />
            <rect fill="var(--ink)" x="9" y="2" width="6" height="6" rx="1.5" />
            <rect x="2" y="16" width="6" height="6" rx="1.5" />
            <rect x="16" y="16" width="6" height="6" rx="1.5" />
        </>
    ),
    dict: (
        <>
            <path fill="var(--ink)" d="M12 6C9 4 6 3 2 4v15c4-1 7 0 10 2Z" />
            <path d="M12 6c3-2 6-3 10-2v15c-4-1-7 0-10 2Z" />
            <path d="m5 9 4 1m-4 3 3 .7m7-4 4-1m-4 5 3-.7" />
        </>
    ),
    giftManager: (
        <>
            <path fill="var(--ink)" d="M4 11v10h16V11" />
            <rect x="2" y="7" width="20" height="5" rx="1.5" />
            <path d="M12 7v14m0-14C12 0 5 1 6 5q.5 2 6 2c0-7 7-6 6-2q-.5 2-6 2Z" />
        </>
    ),
    helloworld: (
        <>
            <rect x="1.5" y="3.5" width="21" height="17" rx="3" />
            <path fill="var(--ink)" d="M2 8h20V6a2 2 0 0 0-2-2H4Q2 4 2 6Z" />
            <path d="m8 12-2 2 2 2m8-4 2 2-2 2m-3-5-2 6" />
        </>
    ),
    log: (
        <>
            <path fill="var(--ink)" d="M8 6H4a1 1 0 0 0-1 1v13q0 2 2 2h12v-4" />
            <path d="M7 2h11l3 3v13H7Z" />
            <path d="M11 7h5m-5 4h6m-6 3h3" />
        </>
    ),
    mail: (
        <>
            <path fill="var(--ink)" d="m2 9 10-7 10 7v10q0 2-2 2H4q-2 0-2-2Z" />
            <path d="M6 12V5h12v7M2 9l10 7L22 9M3 20l6-6m6 0 6 6M9 9h6" />
        </>
    ),
    monitor: (
        <>
            <rect x="2" y="3" width="20" height="15" rx="2" />
            <path fill="var(--ink)" d="M3 15h18v2H3Z" />
            <path d="M12 18v3m-4 0h8M5 10h3l2-4 3 7 2-4h4" />
        </>
    ),
    photo: (
        <>
            <path fill="var(--ink)" d="M3 6 17 2l4 14-14 4Z" />
            <rect x="6" y="6" width="16" height="15" rx="2" />
            <path fill="var(--ink)" d="m6 17 4-4 3 3 4-5 5 6v2q0 2-2 2H8q-2 0-2-2Z" />
            <circle cx="11" cy="10" r=".8" />
        </>
    ),
    realip: (
        <>
            <circle cx="11" cy="11" r="9" />
            <path d="M2 11h18M11 2c-5 5-5 13 0 18 5-5 5-13 0-18Z" />
            <path fill="var(--ink)" d="m13 13 9 3-4 2-2 4Z" />
        </>
    ),
    replacePage: (
        <>
            <rect x="2" y="3" width="20" height="18" rx="2" />
            <path fill="var(--ink)" d="M3 9h6v11H3Z" />
            <path d="M2 8h20m-9 5h5m-5 4h3" />
        </>
    ),
    business: (
        <>
            <rect x="2" y="7" width="20" height="14" rx="2" />
            <path d="M8 7V3h8v4M2 13h20" />
            <rect fill="var(--ink)" x="10" y="11" width="4" height="4" rx="1" />
        </>
    ),
    extension: <path fill="var(--ink)" d="m12 2 9 5v10l-9 5-9-5V7Zm9 5-9 5-9-5m9 5v10" />,
    example: <path d="m8 7-6 5 6 5M16 7l6 5-6 5m-2-14-4 18" />,
};
const colors: Partial<Record<keyof typeof drawings, string>> = {
    dept: 'mint',
    dict: 'blue',
    giftManager: 'clay',
    helloworld: 'gold',
    log: 'mint',
    mail: 'blue',
    monitor: 'clay',
    photo: 'gold',
    realip: 'mint',
    replacePage: 'blue',
};

export function PluginIcon({ plugin }: { plugin: Pick<Plugin, 'id' | 'category'> }) {
    const key = Object.hasOwn(drawings, plugin.id) ? (plugin.id as keyof typeof drawings) : plugin.category;
    const shade =
        colors[key] ??
        ['mint', 'clay', 'blue', 'gold'][plugin.id.split('').reduce((total, c) => total + c.charCodeAt(0), 0) % 4];
    return (
        <span className={'plugin-icon ' + shade} aria-hidden="true">
            <svg
                width="28"
                height="28"
                viewBox="0 0 24 24"
                stroke="currentColor"
                strokeWidth="1.75"
                strokeLinecap="round"
                strokeLinejoin="round"
                fill="white"
            >
                {drawings[key]}
            </svg>
        </span>
    );
}
