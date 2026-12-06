(() => {
    const staging = location.origin === 'https://staging.pax.dev';
    if (window.top !== window || (!staging && location.origin !== 'https://www.pax.dev')) return;
    const id = 'G-MG3GLRDHYR';
    window.dataLayer ||= [];
    function gtag() { window.dataLayer.push(arguments); }
    window.gtag = gtag;
    gtag('consent', 'default', {ad_storage: 'denied', ad_user_data: 'denied', ad_personalization: 'denied', analytics_storage: 'granted'});
    gtag('js', new Date());
    const ref = document.referrer && new URL(document.referrer);
    gtag('config', id, {
        ...(staging ? {debug_mode: true} : {}),
        page_location: location.origin + location.pathname,
        page_referrer: ref ? ref.origin + (ref.origin === location.origin ? ref.pathname : '/') : '',
        cookie_domain: 'none', allow_google_signals: false, allow_ad_personalization_signals: false,
    });
    const ctas = ['hero', 'footer'];
    const ai = [...ctas, 'steerable'];
    const placements = new Map([
        ['copy_install', ctas], ['copy_ai_prompt', ai], ['open_in_codex', ai],
        ['view_source', [...ctas, 'paxflix', 'cube', 'steerable', 'toolkit', 'open_source', 'oscilloscope']],
    ]);
    window.paxSiteAction = (name, placement) => {
        if (placements.get(name)?.includes(placement)) gtag('event', name, {placement, send_to: id});
    };
    const tag = document.createElement('script');
    tag.async = true;
    tag.referrerPolicy = 'no-referrer';
    tag.src = 'https://www.googletagmanager.com/gtag/js?id=' + id;
    document.head.append(tag);
})();
