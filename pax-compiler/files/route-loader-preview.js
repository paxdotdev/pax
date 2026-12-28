// Only literal, unambiguous LoaderPax routes reach this table. The real
// Router selects content once the application starts.
(() => {
    const template = document.currentScript.previousElementSibling;
    const route = new URLSearchParams(location.search).get('pax_route');
    let path = route === null ? location.pathname : '/';
    if (route?.startsWith('/') && !route.startsWith('//')) {
        try {
            const candidate = new URL(route, location.origin);
            if (candidate.origin === location.origin) path = candidate.pathname;
        } catch { /* Use the same root fallback as browserRouteLocation. */ }
    }
    const segments = path.split('/').filter(Boolean).map(s => {
        try { return decodeURIComponent(s); } catch { return s; }
    });
    if (segments.some(s => s.includes('/')) || !PAX_PREVIEW_PATHS.includes('/' + segments.join('/'))) {
        template.remove();
        return;
    }
    const preview = template.content.firstElementChild;
    preview.dataset.paxRoutePreview = '';
    template.replaceWith(preview);
})();
