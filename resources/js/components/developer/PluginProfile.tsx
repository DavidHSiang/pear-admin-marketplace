import { useState } from 'react';
import { accessLabel, accessLabels, type PluginAccess } from '@/marketplace/access';
import { Form } from '@inertiajs/react';
import { categories, type Category } from '@/marketplace/catalog';
import { focusError, Notice } from './DeveloperShell';

export type PluginSummary = PluginAccess & {
    id: number;
    plugin_key: string;
    name: string;
    category: Category;
};
export type Plugin = PluginSummary & {
    description: string;
    required: string[];
    optional: string[];
    default_enabled: boolean;
    has_release: boolean;
    listed: boolean;
};

function dependencies(value: string) {
    return value.split(/[\s,，]+/).filter(Boolean);
}

type Fields = {
    name: string;
    category: string;
    plugin_key?: string;
    access?: PluginAccess['access'];
    price_cents?: string;
    description: string;
    required: string;
    optional: string;
    default_enabled?: string;
};

function toCents(value: string) {
    const parts = /^(\d{1,6})(?:[.](\d{1,2}))?$/.exec(value);
    return parts ? Number(parts[1] + (parts[2] ?? '').padEnd(2, '0')) : 0;
}

const visibility = {
    free: '上架后所有人可下载。',
    private: '仅自己可见，可存入个人插件库下载。',
    paid: '审核通过后公开展示售价，暂未开放购买。',
};

export function PluginForm({
    plugin,
    canPublishPaid,
    close,
}: {
    plugin: Plugin | null;
    canPublishPaid: boolean;
    close: () => void;
}) {
    const [access, setAccess] = useState<PluginAccess['access']>(plugin?.access ?? 'free');
    const choices = (Object.keys(accessLabels) as PluginAccess['access'][]).filter(
        (key) => key !== 'paid' || canPublishPaid,
    );
    const pricing = !plugin && access === 'paid';
    return (
        <section className="dev-panel">
            <h1>{plugin ? '编辑资料' : '新建插件'}</h1>
            <p className="hint">
                请与插件清单 <code>plugin.toml</code> 保持一致。修改资料不会改动已有修订。
            </p>
            <Form<Fields>
                method={plugin ? 'patch' : 'post'}
                action={plugin ? '/developer/plugins/' + plugin.id : '/developer/plugins'}
                transform={(data) => ({
                    ...data,
                    ...(!plugin && { access, price_cents: access === 'paid' ? toCents(data.price_cents ?? '') : 0 }),
                    required: dependencies(data.required),
                    optional: dependencies(data.optional),
                    default_enabled: data.default_enabled === 'yes',
                })}
                className="field-stack"
                onError={focusError}
                onSuccess={close}
                disableWhileProcessing
            >
                {({ errors, processing }) => (
                    <>
                        <div className="field-pair">
                            <div className="field">
                                <label htmlFor="plugin-key">插件 ID</label>
                                <input
                                    id="plugin-key"
                                    name={plugin ? undefined : 'plugin_key'}
                                    readOnly={!!plugin}
                                    required={!plugin}
                                    defaultValue={plugin?.plugin_key}
                                    maxLength={64}
                                    spellCheck="false"
                                    autoCapitalize="none"
                                    aria-invalid={!!errors.plugin_key}
                                    aria-describedby="key-hint"
                                />
                                <small id="key-hint">
                                    {plugin ? '创建后不可修改。' : '字母开头，仅限英文字母、数字、短横线或下划线。'}
                                </small>
                                <Notice>{errors.plugin_key}</Notice>
                            </div>
                            <div className="field">
                                <label htmlFor="plugin-name">插件名称</label>
                                <input
                                    id="plugin-name"
                                    name="name"
                                    maxLength={255}
                                    defaultValue={plugin?.name}
                                    required
                                    aria-invalid={!!errors.name}
                                />
                                <Notice>{errors.name}</Notice>
                            </div>
                        </div>
                        {!plugin && (
                            <fieldset className="access-choice">
                                <legend>发布方式{canPublishPaid && '与售价'}（创建后不可修改）</legend>
                                <div>
                                    {choices.map((key) => (
                                        <label key={key}>
                                            <input
                                                type="radio"
                                                name="access"
                                                value={key}
                                                checked={access === key}
                                                onChange={() => setAccess(key)}
                                                aria-describedby="access-note"
                                                aria-invalid={!!errors.access}
                                            />
                                            {accessLabels[key]}
                                        </label>
                                    ))}
                                </div>
                                <p className="hint" id="access-note">
                                    {visibility[access]}
                                </p>
                                <Notice>{errors.access}</Notice>
                            </fieldset>
                        )}
                        <div className={pricing ? 'field-pair' : undefined}>
                            {pricing && (
                                <div className="field">
                                    <label htmlFor="price_cents">售价（人民币元）</label>
                                    <input
                                        id="price_cents"
                                        name="price_cents"
                                        inputMode="decimal"
                                        placeholder="0.01 – 999999.99"
                                        pattern="(?!0+([.]0+)?$)[0-9]{1,6}([.][0-9]{1,2})?"
                                        title="请填写 0.01 到 999999.99 元，最多两位小数"
                                        required
                                        aria-invalid={!!errors.price_cents}
                                    />
                                    <Notice>{errors.price_cents}</Notice>
                                </div>
                            )}
                            <div className="field">
                                <label htmlFor="category">分类</label>
                                <select
                                    name="category"
                                    id="category"
                                    defaultValue={plugin?.category ?? 'business'}
                                    aria-invalid={!!errors.category}
                                >
                                    {Object.entries(categories).map(([id, label]) => (
                                        <option key={id} value={id}>
                                            {label}
                                        </option>
                                    ))}
                                </select>
                                <Notice>{errors.category}</Notice>
                            </div>
                        </div>
                        <div className="field">
                            <label htmlFor="description">插件介绍</label>
                            <textarea
                                rows={3}
                                maxLength={10000}
                                id="description"
                                name="description"
                                defaultValue={plugin?.description}
                                required
                                aria-invalid={!!errors.description}
                            />
                            <Notice>{errors.description}</Notice>
                        </div>
                        <div className="field-pair">
                            {(['required', 'optional'] as const).map((field) => (
                                <div className="field" key={field}>
                                    <label htmlFor={field}>{field === 'required' ? '必需依赖' : '可选依赖'}</label>
                                    <input
                                        id={field}
                                        name={field}
                                        defaultValue={plugin?.[field].join(', ')}
                                        spellCheck="false"
                                        aria-invalid={!!errors[field]}
                                        aria-describedby="deps-hint"
                                    />
                                    <Notice>{errors[field]}</Notice>
                                </div>
                            ))}
                        </div>
                        <p className="hint" id="deps-hint">
                            按清单顺序填写插件 ID，多个用逗号隔开。没有依赖时留空。
                        </p>
                        <label className="check-field">
                            <input
                                type="checkbox"
                                name="default_enabled"
                                value="yes"
                                defaultChecked={plugin?.default_enabled ?? true}
                            />
                            默认启用
                        </label>
                        <Notice>{errors.default_enabled}</Notice>
                        <div className="actions">
                            <button className="primary" type="submit" disabled={processing}>
                                保存草稿
                            </button>
                            <button type="button" onClick={close}>
                                取消
                            </button>
                        </div>
                    </>
                )}
            </Form>
        </section>
    );
}

function ListingControl({ plugin }: { plugin: Plugin }) {
    return (
        <Form
            method="post"
            action={'/developer/plugins/' + plugin.id + '/listing'}
            transform={() => ({ listed: !plugin.listed })}
            className="listing-control"
            options={{ preserveScroll: true }}
            disableWhileProcessing
            onBefore={() => !plugin.listed || window.confirm('下架「' + plugin.name + '」并从市场隐藏？')}
            onError={focusError}
        >
            {({ processing, errors }) => (
                <>
                    <p className="hint">{plugin.listed ? '已上架 · 暂未开放购买' : '已下架'}</p>
                    <button className="secondary" type="submit" disabled={processing}>
                        {plugin.listed ? '下架' : '上架'}
                    </button>
                    <Notice>{Object.values(errors)[0]}</Notice>
                </>
            )}
        </Form>
    );
}

export function PluginProfile({ plugin, edit }: { plugin: Plugin; edit?: () => void }) {
    return (
        <section className="dev-panel">
            <div className="panel-heading">
                <div>
                    <h1>{plugin.name}</h1>
                    <code>{plugin.plugin_key}</code>
                    <span className="access-label">{accessLabel(plugin)}</span>
                </div>
                {edit ? (
                    <button type="button" className="secondary" onClick={edit}>
                        编辑资料
                    </button>
                ) : (
                    <span className="hint">仅可查看</span>
                )}
            </div>
            {edit && plugin.access === 'paid' && plugin.has_release && <ListingControl plugin={plugin} />}
            <p className="long-copy">{plugin.description}</p>
            <dl className="plugin-facts">
                <div>
                    <dt>分类</dt>
                    <dd>{categories[plugin.category]}</dd>
                </div>
                <div>
                    <dt>默认启用</dt>
                    <dd>{plugin.default_enabled ? '是' : '否'}</dd>
                </div>
                <div>
                    <dt>必需依赖</dt>
                    <dd>{plugin.required.join(' → ') || '无'}</dd>
                </div>
                <div>
                    <dt>可选依赖</dt>
                    <dd>{plugin.optional.join(' → ') || '无'}</dd>
                </div>
            </dl>
        </section>
    );
}
