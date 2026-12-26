import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/react';

// Register before Inertia. Restoring an in-document fragment must keep the existing catalog and filters.
if (typeof window !== 'undefined') {
    window.addEventListener('popstate', (event) => {
        if (!document.querySelector('.market') || !['/', '/marketplace/index.html'].includes(location.pathname)) return;
        if (event.state && event.state.page?.component !== 'Marketplace/Index') return;
        event.stopImmediatePropagation();
        window.dispatchEvent(new Event('marketplace:restore'));
    });
}

void createInertiaApp({
    serverHead: true,
    progress: {
        color: '#116650',
    },
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
