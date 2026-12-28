import {requestPreparationFrame} from './utils/shared-work-budget';
import {abortable} from './utils/abortable';
import type {WebInitOptions, MountedApp, Glue, ApplicationOptions, ApplicationSurface} from './index';

type HostFactory = () => {initApplication(options: ApplicationOptions): Promise<ApplicationSurface>};

type LoaderOptions = WebInitOptions & {loaderPrepBeforeExitMs?: number};

// Both downloads may start early only while the standalone page can show
// the default preview and the initial route opted into preparation.
export function canOverlapLoaderRequests(options: LoaderOptions): boolean {
    return !!options.documentRouting && options.loaderExit === 'first_viewport'
        && (options.loaderPrepBeforeExitMs ?? 0) > 0 && !document.hidden && !options.signal?.aborted
        && !!options.element.querySelector(':scope > [data-pax-default-loader]');
}

/** One loading experience owns two application lifetimes and their publication gate. */
export async function startLoadingApplication(options: LoaderOptions,
    glue: Glue, createHost: HostFactory): Promise<MountedApp> {
    const loadAdapter = () => abortable(
        import(new URL('./__wasm_split.js', new URL(options.cartridgeUrl, document.baseURI)).href),
        options.signal);
    // A library with several runnable roots can have a startup screen for
    // only some of them. A silent root still needs its own interest in the
    // application download while a sibling can cancel its loading screen.
    if (glue.paxHasLoadingScreen?.(options.entry ?? '') === false) {
        const split = await loadAdapter();
        options.signal?.throwIfAborted();
        const release = split.acquire();
        try {
            await abortable(split.loader.load(), options.signal);
        } finally {
            release();
        }
        options.signal?.throwIfAborted();
        return createHost().initApplication({...options, glue});
    }
    const container = document.createElement('div');
    container.className = 'pax-loading-host';
    options.element.appendChild(container);
    const mainSlot = document.createElement('div');
    const loaderSlot = document.createElement('div');
    mainSlot.className = 'pax-loading-main';
    loaderSlot.className = 'pax-loading-overlay';
    container.appendChild(mainSlot);
    container.appendChild(loaderSlot);
    const split = await loadAdapter().catch(error => { container.remove(); throw error; });
    const adapter = split.loader;
    const prepareLoader = () => createHost().initApplication({...options, glue, element: loaderSlot,
        loader: true, holdPresentation: true, yieldMount: true, pageScroll: false, documentRouting: false});
    const preparingLoader = prepareLoader();
    let attempt: AbortController | undefined;
    let earlyRelease: (() => void) | undefined;
    const abort = () => { earlyRelease?.(); attempt?.abort(); };
    options.signal?.addEventListener('abort', abort, {once: true});
    // Only overlap the request when the standalone page already has a visible
    // preview. The first attempt takes over this lease after loader publication.
    if (split.acquire && adapter.prime && canOverlapLoaderRequests(options)) {
        earlyRelease = split.acquire();
        adapter.prime();
    }
    let loader = await preparingLoader.catch(error => {
        options.signal?.removeEventListener('abort', abort);
        earlyRelease?.();
        container.remove();
        throw error;
    });
    let loaderExiting = false;
    let main: ApplicationSurface | undefined;
    let mountFailure: Promise<never> | undefined;
    let closed = false;
    let generation = 0;
    let received = 0;
    let total: number | undefined;
    let mountPercent: number | undefined;
    let request: ((action: string) => void) | undefined;
    let poll = 0;
    const update = (next: string, error?: string, retry = false, cancel = false) => {
        if (closed) return;
        loader.chassis?.loading_update(next, received, total, error, retry, cancel, generation - 1, mountPercent);
        container.dataset.paxLoading = next;
    };
    const pump = () => {
        if (closed) return;
        const action = loader.chassis?.take_loading_request();
        if (action === 'cancel') attempt?.abort();
        if (action) request?.(action);
        poll = requestAnimationFrame(pump);
    };
    const waitFrame = async (signal = options.signal, deadline?: number) => {
        signal?.throwIfAborted();
        let timer: number | undefined, raf: number | undefined;
        const frame = new Promise<void>(resolve => {
            if (deadline === undefined) {
                requestPreparationFrame(resolve);
            } else {
                // A suspended refresh must not keep input behind the loader.
                raf = requestAnimationFrame(() => resolve());
                timer = window.setTimeout(resolve, Math.min(0x7fffffff, Math.ceil(deadline - performance.now())));
            }
        });
        try {
            await abortable(mountFailure ? Promise.race([frame, mountFailure]) : frame, signal);
            signal?.throwIfAborted();
        } finally {
            if (timer !== undefined) window.clearTimeout(timer);
            if (raf !== undefined) cancelAnimationFrame(raf);
        }
    };
    try {
        pump();
        while (!loader.publish()) { await waitFrame(); options.signal?.throwIfAborted(); }
        // Keep the HTML preview through renderer setup, including any frames
        // spent waiting for the loader's first visible surface.
        options.element.querySelector(':scope > [data-pax-default-loader]')?.remove();
        for (;;) {
            options.signal?.throwIfAborted();
            attempt = new AbortController();
            const current = ++generation;
            received = 0;
            total = undefined;
            mountPercent = undefined;
            // The module belongs to the shared Wasm runtime. A cancelled view
            // releases its interest; another live application may still need it.
            const release = earlyRelease ?? (split.acquire ? split.acquire() : () => adapter.cancel());
            earlyRelease = undefined;
            attempt.signal.addEventListener('abort', release, {once: true});
            // Observers synchronously replay the shared module's latest transfer.
            // Reset this view first, and never seed a retry with a failed transfer.
            update('downloading', undefined, false, true);
            const unobserve = adapter.observe((state: any) => {
                if (current !== generation || attempt?.signal.aborted
                    || state.phase === 'cancelled' || state.phase === 'error') return;
                received = state.received ?? received;
                total = state.total ?? total;
                if (state.phase === 'downloading') update('downloading', undefined, false, true);
                else if (state.phase === 'ready' || state.phase === 'compiled' || state.phase === 'installing') update('preparing');
            });
            try {
                await new Promise<void>((resolve, reject) => {
                    const signal = attempt!.signal;
                    const stop = () => reject(signal.reason);
                    signal.addEventListener('abort', stop, {once: true});
                    adapter.load().then(() => { signal.removeEventListener('abort', stop); resolve(); },
                        (error: unknown) => { signal.removeEventListener('abort', stop); reject(error); });
                });
                attempt.signal.throwIfAborted();
                update('preparing', undefined, false, true);
                main = await createHost().initApplication({...options, glue, element: mainSlot,
                    holdPresentation: true, yieldMount: true, signal: attempt.signal,
                    onMountProgress(percent) {
                        if (current !== generation || attempt?.signal.aborted || closed
                            || container.dataset.paxLoading !== 'preparing' || percent <= (mountPercent ?? -1)) return;
                        mountPercent = percent;
                        update('preparing', undefined, false, true);
                    }});
                // First-viewport readiness can precede full mounting. A later
                // failure must interrupt reveal/exit waits just like cancellation.
                mountFailure = main.mounted.then(() => new Promise<never>(() => {}));
                void mountFailure.catch(() => {});
                attempt.signal.throwIfAborted();
                await waitFrame(attempt.signal);
                // Both policies require settled native content and submitted
                // visible surfaces. Revealing also releases deferred mounting.
                const beforeExit = options.loaderExit === 'first_viewport' ? options.loaderPrepBeforeExitMs ?? 0 : 0;
                while (!main.reveal(beforeExit > 0)) await waitFrame(attempt.signal);
                if (options.loaderExit !== 'first_viewport') await abortable(main.mounted, attempt.signal);
                if (beforeExit > 0) {
                    mountPercent = 90;
                    update('preparing', undefined, false, true);
                } else {
                    update('ready');
                }
                await waitFrame(attempt.signal);
                if (beforeExit > 0) {
                    const deadline = performance.now() + beforeExit;
                    try {
                        while (!document.hidden && performance.now() < deadline && main.prepareLoaderExit(deadline)) {
                            mountPercent = 90 + 9 * Math.min(1, 1 - (deadline - performance.now()) / beforeExit);
                            update('preparing', undefined, false, true);
                            await waitFrame(attempt.signal, deadline);
                        }
                    } finally {
                        main.prepareLoaderExit(0);
                    }
                    update('ready');
                    main.releasePresentationClock();
                }
                update('revealing');
                loaderExiting = true;
                loader.chassis!.begin_presentation_exit();
                do { await waitFrame(attempt.signal); }
                while (!loader.chassis!.presentation_exit_complete());
                const headroom = options.loaderPrepHeadroomMs ?? 0;
                if (options.loaderExit === 'first_viewport' && headroom > 0) {
                    const deadline = performance.now() + headroom;
                    while (!document.hidden && performance.now() < deadline && main.prepareLoaderHandoff()) {
                        await waitFrame(attempt.signal, deadline);
                    }
                }
                // A custom loader need not fade every element in its @out.
                // Retire its visible slot even if the remaining mounts are pending.
                loaderSlot.hidden = true;
                loader.finishLoaderExit();
                main.enableInput();
                await abortable(main.mounted, attempt.signal);
                while (!main.publish()) await waitFrame(attempt.signal);
                update('active');
                loader.close();
                loaderSlot.remove();
                break;
            } catch (error) {
                mountFailure = undefined;
                main?.close();
                if (main) await main.closed;
                main = undefined;
                // A handoff can fail after exit starts. Retire the exited loader
                // lifetime and prepare a fresh one for error/retry in that case.
                if (loaderExiting && !options.signal?.aborted) {
                    loader.close();
                    await loader.closed;
                    // The replacement needs layout for native measurement; its
                    // own held-presentation region prevents an unprepared flash.
                    loaderSlot.hidden = false;
                    loader = await prepareLoader();
                    while (!loader.publish()) await waitFrame();
                    loaderExiting = false;
                }
                options.signal?.throwIfAborted();
                unobserve?.(); release();
                const cancelled = attempt.signal.aborted;
                const retryable = !(error instanceof WebAssembly.RuntimeError) && adapter.state?.retryable !== false;
                update(cancelled ? 'cancelled' : 'failed', String(error), retryable);
                // A failed attempt stays visible and actionable. The caller's
                // AbortSignal still closes the entire invocation immediately.
                await new Promise<void>((resolve, reject) => {
                    const stop = () => { request = undefined; reject(options.signal?.reason); };
                    options.signal?.addEventListener('abort', stop, {once: true});
                    request = action => {
                        if (action !== 'retry' || !retryable) return;
                        options.signal?.removeEventListener('abort', stop);
                        request = undefined;
                        resolve();
                    };
                });
            } finally { unobserve?.(); release(); }
        }
    } catch (error) {
        closed = true;
        earlyRelease?.();
        options.signal?.removeEventListener('abort', abort);
        loader.close(); main?.close(); container.remove();
        throw error;
    } finally {
        cancelAnimationFrame(poll);
    }
    void main!.closed.then(() => options.signal?.removeEventListener('abort', abort));
    return {
        closed: main!.closed.then(() => { container.remove(); }),
        request: bytes => main!.request(bytes),
        close() { if (closed) return; closed = true; main!.close(); container.remove(); },
    };
}
