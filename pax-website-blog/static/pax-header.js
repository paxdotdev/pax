// Articles never wait for Pax. Only this reserved navigation region is enhanced.
export function navigationDestination(detail, base) {
    if (!detail || typeof detail.url !== "string") return null;
    let url;
    try { url = new URL(detail.url, base); } catch { return null; }
    if (!['http:', 'https:'].includes(url.protocol)) return null;
    return {url: url.href, newTab: detail.target === 'new'};
}

export function enhanceHeader(header, loadPax) {
    const menu = header.querySelector('.pax-menu');
    const compact = window.matchMedia('(max-width: 759px)');
    const dismissOutside = event => {
        if (menu.open && !menu.contains(event.target)) menu.open = false;
    };
    document.addEventListener('pointerdown', dismissOutside);
    document.addEventListener('focusin', dismissOutside);
    document.addEventListener('keydown', event => {
        if (event.key !== 'Escape' || !menu.open) return;
        menu.open = false;
        menu.querySelector('summary').focus();
    });
    menu.addEventListener('click', event => {
        if (event.target.closest('a')) menu.open = false;
    });
    // The compact disclosure needs no Wasm. Enhance once, on first desktop
    // layout, and reuse that mount after subsequent rotations.
    let started = false;
    const syncLayout = () => {
        if (compact.matches) return;
        menu.open = false;
        if (!started) {
            started = true;
            void mountDesktopHeader(header, loadPax, compact);
        }
    };
    compact.addEventListener('change', syncLayout);
    syncLayout();
}

async function mountDesktopHeader(header, loadPax, compact) {
    const mount = header.querySelector('[data-pax-header-mount]');
    const fallback = header.querySelector('.pax-header-fallback');
    const controller = new AbortController();
    const close = () => controller.abort();
    // Retain a bfcache-restored instance; do not turn Back into another startup.
    window.addEventListener('pagehide', event => { if (!event.persisted) close(); });
    mount.addEventListener('pax-navigate', event => {
        const destination = navigationDestination(event.detail, document.baseURI);
        if (!destination) return;
        if (destination.newTab) window.open(destination.url, '_blank', 'noopener');
        else window.location.assign(destination.url);
    });
    try {
        const Pax = await loadPax();
        await Pax.init_web({
            element: mount,
            cartridgeUrl: new URL('_pax/header/pax-cartridge', import.meta.url).href,
            pageScroll: false,
            documentRouting: false,
            signal: controller.signal,
        });
        // Let the first native text/canvas presentation reach the screen before
        // replacing the fallback. It stays available to keyboard/assistive users.
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        if (controller.signal.aborted) return;
        header.dataset.paxReady = 'true';
        // The HTML links provide keyboard semantics; the canvas region must not
        // introduce a duplicate keyboard stop or replace a focused fallback link.
        for (const element of mount.querySelectorAll('[tabindex]')) element.tabIndex = -1;
        const syncFocus = () => {
            const focused = fallback.contains(document.activeElement);
            header.dataset.htmlFocus = String(focused);
            mount.inert = compact.matches || focused;
        };
        compact.addEventListener('change', syncFocus);
        header.addEventListener('focusin', syncFocus);
        header.addEventListener('focusout', () => queueMicrotask(syncFocus));
        syncFocus();
    } catch (error) {
        close();
        header.dataset.paxReady = 'failed';
        console.warn('Pax header unavailable; using HTML navigation.', error);
    }
}

if (typeof document !== 'undefined') {
    const header = document.querySelector('[data-pax-header]');
    const root = document.documentElement;
    try { root.dataset.theme = root.dataset.paxTheme = localStorage.getItem('pax-site-theme') || 'dark'; } catch { /* optional storage */ }
    if (header) void enhanceHeader(header, () => new Promise((resolve, reject) => {
        const script = document.createElement('script');
        script.src = new URL('_pax/header/pax-interface-web.js', import.meta.url).href;
        script.onload = () => window.Pax?.init_web ? resolve(window.Pax) : reject(new Error('Pax interface missing'));
        script.onerror = () => reject(new Error('Pax header bundle did not load'));
        document.head.append(script);
    }));
}
