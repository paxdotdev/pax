// Shared by the independently packaged blog and website. Never initialize in
// the Pax runtime: mounting a loader, header, or embedded demo isn't navigation.
(() => {
    const staging = location.origin === 'https://staging.pax.dev';
    const live = staging || location.origin === 'https://www.pax.dev';
    const settings = document.getElementById('pax-analytics-settings');
    if (window.top !== window || (!live && !settings)) return;

    const id = 'G-MG3GLRDHYR';
    const key = 'pax.analytics-consent.v1';
    const disable = 'ga-disable-' + id;
    const ctas = ['hero', 'footer'];
    const aiCtas = [...ctas, 'steerable'];
    const placements = new Map([
        ['copy_install', ctas], ['copy_ai_prompt', aiCtas], ['open_in_codex', aiCtas],
        ['view_source', [...ctas, 'paxflix', 'cube', 'steerable', 'toolkit', 'open_source', 'oscilloscope']],
    ]);
    const adsOff = {ad_storage: 'denied', ad_user_data: 'denied', ad_personalization: 'denied'};
    let choice = null;
    let initialized = false;
    const read = () => {
        try { return localStorage.getItem(key); } catch { return choice; }
    };
    function gtag() { window.dataLayer.push(arguments); }

    function start() {
        window[disable] = false;
        if (!initialized) {
            initialized = true;
            window.dataLayer ||= [];
            window.gtag = gtag;
            gtag('consent', 'default', {...adsOff, analytics_storage: 'granted'});
            gtag('js', new Date());
            const ref = document.referrer ? new URL(document.referrer) : null;
            gtag('config', id, {
                // GA requires omitting debug_mode (not setting it to false) in production.
                ...(staging ? {debug_mode: true} : {}),
                // One automatic pageview per document. Never pass URL queries or fragments.
                page_location: location.origin + location.pathname,
                page_referrer: ref ? ref.origin + (ref.origin === location.origin ? ref.pathname : '/') : '',
                cookie_domain: 'none', allow_google_signals: false, allow_ad_personalization_signals: false,
            });
            const tag = document.createElement('script');
            tag.async = true;
            tag.referrerPolicy = 'no-referrer';
            tag.src = 'https://www.googletagmanager.com/gtag/js?id=' + id;
            document.head.append(tag);
        }
        window.paxSiteAction = (name, placement) => {
            if (choice === 'granted' && placements.get(name)?.includes(placement)) {
                gtag('event', name, {placement, send_to: id});
            }
        };
    }

    const buttons = settings?.querySelectorAll('button') || [];
    const status = settings?.querySelector('[role="status"]');

    function apply(value) {
        const previous = choice;
        choice = value === 'granted' || value === 'denied' ? value : null;
        // The preferences page itself never contacts Google.
        if (choice === 'granted' && live && !settings) {
            start();
        } else {
            window[disable] = true;
            delete window.paxSiteAction;
            if (previous === 'granted' && choice !== 'granted') {
                // Our tag uses host-only, root-path cookies; leave other sites' cookies alone.
                for (const name of ['_ga', '_ga_' + id.slice(2)]) {
                    document.cookie = name + '=; Max-Age=0; Path=/; Secure; SameSite=Lax';
                }
            }
        }
        if (status) status.textContent = choice === 'granted' ? 'Your preference: on.' : 'Your preference: off.';
        for (const button of buttons) button.setAttribute('aria-pressed', String(button.value === (choice || 'denied')));
    }
    for (const button of buttons) button.addEventListener('click', () => {
        try { localStorage.setItem(key, button.value); } catch {
            status.textContent = 'Your browser could not save this preference.';
            return;
        }
        apply(button.value);
    });
    window.addEventListener('storage', event => {
        if (event.key === key || event.key === null) apply(read());
    });
    window.addEventListener('pageshow', event => {
        if (event.persisted) apply(read());
    });
    apply(read());
    if (settings) settings.disabled = false;
})();
