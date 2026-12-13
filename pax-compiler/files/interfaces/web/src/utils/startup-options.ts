export type LoaderExit = 'full_mount' | 'first_viewport';

/** Loader exit policy is independent of the incremental-mount scheduling choice. */
export function resolveLoaderExit(config: unknown, override?: LoaderExit): LoaderExit {
    if (override !== undefined && override !== 'full_mount' && override !== 'first_viewport') {
        throw new Error('loaderExit must be full_mount or first_viewport');
    }
    const configured = typeof config === 'object' && config !== null
        && (config as {loader_exit?: unknown}).loader_exit === 'first_viewport';
    return override ?? (configured ? 'first_viewport' : 'full_mount');
}

export function readLoaderOptions(exit?: LoaderExit, headroom?: number, documentPath?: string) {
    const config = readWebConfig() as {
        loader_prep_headroom_ms?: unknown;
        loader_prep_by_route?: Record<string, {before_exit_ms?: unknown; after_exit_ms?: unknown}>;
    } | null;
    const validMs = (ms: unknown): ms is number => typeof ms === 'number'
        && Number.isInteger(ms) && ms >= 0 && ms <= 0xffffffff;
    if (headroom !== undefined && !validMs(headroom)) {
        throw new Error('loaderPrepHeadroomMs must be a nonnegative 32-bit integer in milliseconds');
    }
    const loaderExit = resolveLoaderExit(config, exit);
    // An explicit host budget replaces both parts of document preparation.
    // The compiler normalizes escapes and one optional trailing slash.
    if (documentPath && loaderExit === 'first_viewport' && headroom === undefined) {
        const key = documentPath.length > 1 ? documentPath.replace(/\/$/, '') : documentPath;
        const route = config?.loader_prep_by_route?.[key];
        if (validMs(route?.before_exit_ms) && validMs(route?.after_exit_ms)) {
            return {loaderExit, loaderPrepBeforeExitMs: route.before_exit_ms, loaderPrepHeadroomMs: route.after_exit_ms};
        }
    }
    const configured = config?.loader_prep_headroom_ms;
    return {
        loaderExit,
        loaderPrepBeforeExitMs: 0,
        loaderPrepHeadroomMs: headroom ?? (validMs(configured) ? configured : 200),
    };
}

/** Resolve once in the host and pass the same scheduling choice into Wasm. */
export function resolveStartupOptions(config: unknown, yieldMount?: boolean) {
    if (yieldMount !== undefined && typeof yieldMount !== "boolean") {
        throw new Error("yieldMount must be a boolean");
    }
    const configured = typeof config === "object" && config !== null
        ? (config as {yield_mount?: unknown}).yield_mount : undefined;
    return {yieldMount: yieldMount ?? (configured !== false)};
}

export function readWebConfig(): unknown {
    const element = document.getElementById("pax-web-config");
    let config: unknown = {};
    try { config = JSON.parse(element?.textContent || "{}"); } catch { /* Custom hosts may omit metadata. */ }
    return config;
}

export function readStartupOptions(yieldMount?: boolean) {
    return resolveStartupOptions(readWebConfig(), yieldMount);
}
