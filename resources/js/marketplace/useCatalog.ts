import { useEffect, useState } from 'react';
import { loadCatalog, type Catalog } from './catalog';

export function useCatalog(url: string) {
    const [catalog, setCatalog] = useState<Catalog>();
    const [failed, setFailed] = useState(false);
    const [attempt, setAttempt] = useState(0);

    useEffect(() => {
        const controller = new AbortController();
        loadCatalog(url, controller.signal).then(
            (result) => {
                if (!controller.signal.aborted) setCatalog(result);
            },
            () => {
                if (!controller.signal.aborted) setFailed(true);
            },
        );
        return () => controller.abort();
    }, [url, attempt]);

    function reload() {
        setFailed(false);
        setCatalog(undefined);
        setAttempt(attempt + 1);
    }

    return { catalog, failed, reload };
}
