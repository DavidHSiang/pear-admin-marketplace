import { useRef, useState } from 'react';
import { StoreFrame } from '@/components/marketplace/StoreFrame';
import { Icon } from '@/components/marketplace/Icons';
import { price } from '@/marketplace/access';
import { formatSize, type Package } from '@/marketplace/catalog';
import { themeTargets, type ThemeTarget } from '@/types/revision';

type Theme = {
    target: ThemeTarget;
    id: string;
    name: string;
    author: string;
    description: string;
    version: string;
    api: number;
    preview: string;
} & (Package | { price_cents: number });

function ThemeCard({ theme }: { theme: Theme }) {
    const preview = useRef<HTMLDialogElement>(null);
    const img = '/marketplace/' + theme.preview;
    return (
        <article className="theme-card">
            <button
                className="theme-image"
                type="button"
                aria-label={'放大预览 ' + theme.name}
                onClick={() => preview.current?.showModal()}
            >
                <img alt={theme.name + ' 主题预览'} src={img} loading="lazy" />
            </button>
            <dialog aria-label={theme.name + ' 预览'} ref={preview}>
                <div>
                    <strong>{theme.name}</strong>
                    <button type="button" onClick={() => preview.current?.close()}>
                        关闭预览
                    </button>
                </div>
                <img alt={theme.name + ' 完整预览'} src={img} loading="lazy" />
            </dialog>
            <div className="theme-info">
                <div className="theme-title">
                    <h2>{theme.name}</h2>
                    <span>{themeTargets[theme.target]}</span>
                </div>
                <p>
                    {theme.author && theme.author + ' · '}
                    {theme.id} · v{theme.version}
                </p>
                <p>{theme.description}</p>
                {'file' in theme ? (
                    <>
                        <details>
                            <summary>SHA-256</summary>
                            <code>{theme.sha256}</code>
                        </details>
                        <div className="theme-actions">
                            <span>
                                API {theme.api} · {formatSize(theme.size)}
                            </span>
                            <a
                                className="primary"
                                href={'/marketplace/' + theme.file}
                                download
                                aria-label={'下载 ' + theme.name + ' ZIP'}
                            >
                                下载 ZIP
                            </a>
                        </div>
                    </>
                ) : (
                    <div className="theme-actions">
                        <strong>官方付费 · {price(theme.price_cents)}</strong>
                        <span>暂未开放购买</span>
                    </div>
                )}
            </div>
        </article>
    );
}

export default function Themes({ themes, standalone }: { themes: Theme[]; standalone: boolean }) {
    const [query, setQuery] = useState('');
    const [target, setTarget] = useState('');
    const [access, setAccess] = useState('');
    const results = themes.filter(
        (theme) =>
            (!target || theme.target === target) &&
            (!access || (access === 'free') === 'file' in theme) &&
            [theme.id, theme.name, theme.author, theme.description].some((value) =>
                value.toLowerCase().includes(query.trim().toLowerCase()),
            ),
    );
    return (
        <StoreFrame standalone={standalone}>
            <section className="store-hero" aria-label="查找主题">
                <div className="wrap">
                    <div className="title-row">
                        <h1>主题市场</h1>
                        <a href={standalone ? '/marketplace/index.html' : '/store'}>返回插件市场</a>
                    </div>
                    <div className="store-controls theme-controls">
                        <label>
                            <Icon name="search" />
                            <input
                                type="search"
                                aria-label="搜索主题"
                                value={query}
                                onChange={(event) => setQuery(event.target.value)}
                                placeholder="搜索主题名称、作者或 ID"
                            />
                        </label>
                        <select
                            aria-label="适用范围"
                            value={target}
                            onChange={(event) => setTarget(event.target.value)}
                        >
                            <option value="">全部范围</option>
                            {Object.entries(themeTargets).map(([key, name]) => (
                                <option key={key} value={key}>
                                    {name}
                                </option>
                            ))}
                        </select>
                        <select
                            aria-label="主题价格"
                            value={access}
                            onChange={(event) => setAccess(event.target.value)}
                        >
                            <option value="">全部价格</option>
                            <option value="free">免费</option>
                            <option value="paid">官方付费</option>
                        </select>
                    </div>
                </div>
            </section>
            <div className="wrap store-results">
                <div className="theme-tally">
                    <strong role="status">{results.length} 款主题</strong>
                    <p>下载后，在后台「主题管理」上传 ZIP，预览后启用。</p>
                </div>
                {results.length > 0 ? (
                    <div className="store-grid">
                        {results.map((theme) => (
                            <ThemeCard key={theme.id} theme={theme} />
                        ))}
                    </div>
                ) : (
                    <p>{themes.length ? '没有匹配的主题，请调整筛选条件。' : '暂无已上架的主题。'}</p>
                )}
            </div>
        </StoreFrame>
    );
}
