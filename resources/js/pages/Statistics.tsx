import { Form, Link } from '@inertiajs/react';
import { DateFields } from '@/components/developer/DateFields';
import { DeveloperShell, Logout, Notice, focusError } from '@/components/developer/DeveloperShell';
import { PortalHeader, type PortalUser } from '@/components/developer/PortalHeader';
import { variants as drivers } from '@/types/revision';
import '../../css/statistics.css';

const allDrivers = { ...drivers, connector: '入口包' };
type Row = { day: string; plugin_key: string; version: string; driver: keyof typeof allDrivers; requests: number };
type Filters = { from: string; to: string; plugin: string; driver: string; version: string };
type Props = { user: PortalUser; filters: Filters; rows: Row[]; total: number };
const numbers = new Intl.NumberFormat('zh-CN');

function Search({ filters, operations }: { filters: Filters; operations: boolean }) {
    return (
        <Form
            method="get"
            action="/statistics"
            className="dev-panel stat-filters"
            onError={focusError}
            disableWhileProcessing
        >
            {({ processing, errors }) => (
                <>
                    <DateFields filters={filters} errors={errors} />
                    <div className="field">
                        <label htmlFor="plugin">插件 ID</label>
                        <input
                            id="plugin"
                            name="plugin"
                            maxLength={64}
                            pattern="[A-Za-z][A-Za-z0-9_\x2D]{0,63}"
                            title="插件 ID 以字母开头，只能包含字母、数字、短横线和下划线。"
                            defaultValue={filters.plugin}
                            spellCheck="false"
                            autoCapitalize="none"
                            aria-invalid={!!errors.plugin}
                        />
                        <Notice>{errors.plugin}</Notice>
                    </div>
                    <div className="field">
                        <label htmlFor="driver">安装包</label>
                        <select name="driver" id="driver" defaultValue={filters.driver} aria-invalid={!!errors.driver}>
                            <option value="">全部</option>
                            {Object.entries(operations ? allDrivers : drivers).map(([key, name]) => (
                                <option key={key} value={key}>
                                    {name}
                                </option>
                            ))}
                        </select>
                        <Notice>{errors.driver}</Notice>
                    </div>
                    <div className="field">
                        <label htmlFor="version">版本号</label>
                        <input
                            id="version"
                            name="version"
                            maxLength={128}
                            defaultValue={filters.version}
                            spellCheck="false"
                            aria-invalid={!!errors.version}
                        />
                        <Notice>{errors.version}</Notice>
                    </div>
                    <div className="actions">
                        <button type="submit" disabled={processing} className="primary">
                            查询
                        </button>
                        <Link href="/statistics">重置</Link>
                    </div>
                </>
            )}
        </Form>
    );
}

const dayLength = 86400000;
const ordinal = (day: string) => Date.parse(day + 'T00:00:00Z') / dayLength;
const isoDay = (value: number) => new Date(value * dayLength).toISOString().slice(0, 10);

function buckets(rows: Row[], filters: Filters) {
    const first = rows.reduce(
        (min, row) => Math.min(min, ordinal(row.day)),
        Number.isFinite(ordinal(filters.from)) ? ordinal(filters.from) : Infinity,
    );
    const last = rows.reduce(
        (max, row) => Math.max(max, ordinal(row.day)),
        Number.isFinite(ordinal(filters.to)) ? ordinal(filters.to) : -Infinity,
    );
    const days = last - first + 1;
    const step = Math.max(1, Math.ceil(days / 32));
    const values = Array.from({ length: Math.ceil(days / step) }, (_, index) => {
        const from = first + index * step;
        const to = Math.min(last, from + step - 1);
        const label = from === to ? isoDay(from) : isoDay(from) + ' 至 ' + isoDay(to);
        return { label, requests: 0 };
    });
    for (const row of rows) values[Math.floor((ordinal(row.day) - first) / step)].requests += row.requests;
    return { first: isoDay(first), last: isoDay(last), step, values };
}

function DaySplit({ rows, day }: { rows: Row[]; day: string }) {
    const totals = (Object.keys(allDrivers) as Row['driver'][])
        .map((driver) => ({
            driver,
            count: rows.reduce((sum, row) => (row.driver === driver ? sum + row.requests : sum), 0),
        }))
        .filter((item) => item.count);
    return (
        <figure className="day-split">
            <figcaption>{day} · 请求分布</figcaption>
            <div aria-hidden="true">
                {totals.map(({ driver, count }) => (
                    <span key={driver} className={driver} style={{ flexGrow: count }} />
                ))}
            </div>
            <ul>
                {totals.map(({ driver, count }) => (
                    <li key={driver}>
                        <span aria-hidden="true" className={driver} />
                        {allDrivers[driver]} <b>{numbers.format(count)}</b>
                    </li>
                ))}
            </ul>
        </figure>
    );
}

function Trend({ filters, rows, total }: Pick<Props, 'filters' | 'rows' | 'total'>) {
    const { first, last, step, values } = buckets(rows, filters);
    const peak = values.reduce((best, value) => (value.requests > best.requests ? value : best));
    const connector = rows.reduce((sum, row) => (row.driver === 'connector' ? sum + row.requests : sum), 0);
    return (
        <section className="dev-panel stat-trend" aria-label="下载趋势">
            <div className="panel-heading">
                <div>
                    <h2>下载请求总数</h2>
                    <strong>{numbers.format(total)}</strong>
                </div>
                <p className="hint">{step === 1 ? '按天汇总' : '每 ' + step + ' 天汇总'} · UTC</p>
            </div>
            {connector > 0 && (
                <p className="hint">
                    其中插件包 {numbers.format(total - connector)} 次，入口包 {numbers.format(connector)} 次。
                </p>
            )}
            {first === last ? (
                <DaySplit rows={rows} day={first} />
            ) : (
                <figure>
                    <div className="trend-bars" aria-hidden="true">
                        {values.map((value) => (
                            <div
                                key={value.label}
                                title={value.label + ' · ' + numbers.format(value.requests) + ' 次'}
                                style={{ height: (value.requests / peak.requests) * 100 + '%' }}
                            />
                        ))}
                    </div>
                    <div className="trend-axis">
                        <span>{first}</span>
                        <span>{last}</span>
                    </div>
                    <figcaption className="hint">
                        峰值为 {peak.label} 的 {numbers.format(peak.requests)} 次请求。
                    </figcaption>
                </figure>
            )}
        </section>
    );
}

function Requests({ title, rows }: { title: string; rows: Row[] }) {
    if (!rows.length) return null;
    return (
        <section className="dev-panel">
            <h2>{title}</h2>
            <table className="request-table" aria-label={title}>
                <thead>
                    <tr>
                        <th scope="col">日期（UTC）</th>
                        <th scope="col">插件 ID</th>
                        <th scope="col">版本号</th>
                        <th scope="col">安装包</th>
                        <th scope="col">请求数</th>
                    </tr>
                </thead>
                <tbody>
                    {rows.map((row, index) => (
                        <tr key={index}>
                            <td data-label="日期（UTC）">{row.day}</td>
                            <td data-label="插件 ID">{row.plugin_key}</td>
                            <td data-label="版本号">{row.version}</td>
                            <td data-label="安装包">{allDrivers[row.driver]}</td>
                            <td data-label="请求数">{numbers.format(row.requests)}</td>
                        </tr>
                    ))}
                </tbody>
            </table>
        </section>
    );
}

export default function Statistics({ user, filters, rows, total }: Props) {
    const operations = user.role === 'operator';
    return (
        <DeveloperShell title="下载统计" actions={<Logout />}>
            <PortalHeader user={user} current="statistics" />
            <div className="portal-title">
                <h1>下载统计</h1>
                <p className="hint">
                    {operations ? '统计全站插件包和市场入口包。' : '仅统计你名下的插件包。'}按 UTC 日期记录返回 200 的
                    GET 请求，重试会重复计数。HEAD 和失败请求不计入。
                </p>
            </div>
            <div className="portal-stack">
                <Search filters={filters} operations={operations} key={JSON.stringify(filters)} />
                {rows.length ? (
                    <>
                        <Trend filters={filters} rows={rows} total={total} />
                        <Requests title="插件包明细" rows={rows.filter((row) => row.driver !== 'connector')} />
                        <Requests title="入口包明细" rows={rows.filter((row) => row.driver === 'connector')} />
                    </>
                ) : (
                    <div className="dev-panel portal-empty">
                        <strong>暂无下载请求</strong>当前范围内没有成功的下载记录。
                    </div>
                )}
            </div>
        </DeveloperShell>
    );
}
