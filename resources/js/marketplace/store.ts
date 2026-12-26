import { useState } from 'react';
import { usePage } from '@inertiajs/react';
import { isCategory, isDriver, type Filters } from './catalog';

function readFilters(url: string): Filters {
    const params = new URL(url, 'https://localhost').searchParams;
    const unique = (key: string) => (params.getAll(key).length === 1 ? (params.get(key) ?? '') : '');
    const q = unique('q');
    const category = unique('category');
    const db = unique('db');
    return {
        q: /^[^\p{Cc}\u2028\u2029\uFFFD]{1,100}$/u.test(q) ? q.trim() : '',
        category: isCategory(category) ? category : '',
        db: isDriver(db) ? db : '',
    };
}

function query(filters: Filters) {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(filters)) {
        if (value.trim()) params.set(key, value.trim());
    }
    return params.size ? '?' + params.toString() : '';
}

export function useStoreFilters() {
    const { url } = usePage();
    const [filters, setFilters] = useState(() => readFilters(typeof location === 'undefined' ? url : location.href));

    function update(changes: Partial<Filters>) {
        const next = { ...filters, ...changes };
        history.replaceState(history.state, '', location.pathname + query(next));
        setFilters(next);
    }

    return { ...filters, db: filters.db || ('sqlite' as const), suffix: query(filters), update };
}
