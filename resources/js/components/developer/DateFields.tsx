import { useState } from 'react';
import { Notice } from './DeveloperShell';

type Dates = { from: string; to: string };

export function DateFields({ filters, errors }: { filters: Dates; errors: Partial<Dates> }) {
    const [start, setStart] = useState(filters.from);
    return (
        <>
            <div className="field">
                <label htmlFor="from">开始日期</label>
                <input
                    id="from"
                    name="from"
                    type="date"
                    value={start}
                    max="9999-12-31"
                    onChange={(event) => setStart(event.target.value)}
                    aria-invalid={!!errors.from}
                />
                <Notice>{errors.from}</Notice>
            </div>
            <div className="field">
                <label htmlFor="to">结束日期</label>
                <input
                    id="to"
                    name="to"
                    type="date"
                    min={start}
                    max="9999-12-31"
                    defaultValue={filters.to}
                    aria-invalid={!!errors.to}
                />
                <Notice>{errors.to}</Notice>
            </div>
        </>
    );
}
