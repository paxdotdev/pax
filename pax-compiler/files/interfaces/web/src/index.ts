import {WebPresentation} from "./classes/web-presentation";
import {sharedWorkBudget, requestPreparationFrame} from "./utils/shared-work-budget";
import {canOverlapLoaderRequests, startLoadingApplication} from "./loading";
import {abortable} from "./utils/abortable";
import {captureStartupProfile} from "./utils/startup-profile";
import type {PaxChassisWeb} from "./types/pax-chassis-web";
import {ObjectManager} from "./pools/object-manager";
import {
    ANY_CREATE_PATCH,
    SLIDER_UPDATE_PATCH,
    BUTTON_UPDATE_PATCH,
    CHECKBOX_UPDATE_PATCH,
    DROPDOWN_UPDATE_PATCH,
    FRAME_UPDATE_PATCH,
    IMAGE_LOAD_PATCH,
    PHOTO_PICKER_UPDATE_PATCH,
    SCROLLER_UPDATE_PATCH,
    SUPPORTED_OBJECTS,
    TEXTBOX_UPDATE_PATCH,
    TEXT_UPDATE_PATCH,
    RADIO_LIST_UPDATE_PATCH,
    EVENT_BLOCKER_UPDATE_PATCH,
    NAVIGATION_PATCH,
    NATIVE_IMAGE_UPDATE_PATCH,
    SET_CURSOR_PATCH,
    SCREENSHOT_PATCH,
    NATIVE_MASK_UPDATE_PATCH,
} from "./pools/supported-objects";
import {preloadManifestFonts} from "./classes/text";
import {NativeElementPool} from "./classes/native-element-pool";
import {NativeMessageProfile} from "./classes/native-message-profile";
import {AnyCreatePatch} from "./classes/messages/any-create-patch";
import {TextUpdatePatch} from "./classes/messages/text-update-patch";
import {CheckboxUpdatePatch} from "./classes/messages/checkbox-update-patch";
import {FrameUpdatePatch} from "./classes/messages/frame-update-patch";
import {RadioListUpdatePatch} from "./classes/messages/radio-list-update-patch";
import {EventBlockerUpdatePatch} from "./classes/messages/event-blocker-update-patch";
import {ImageLoadPatch} from "./classes/messages/image-load-patch";
import {ScrollerUpdatePatch} from "./classes/messages/scroller-update-patch";
import {setupEventListeners} from "./events/listeners";
import "./styles/pax-web.css";
import { ButtonUpdatePatch } from "./classes/messages/button-update-patch";
import { PhotoPickerUpdatePatch } from "./classes/messages/photo-picker-update-patch";
import { TextboxUpdatePatch } from "./classes/messages/textbox-update-patch";
import { DropdownUpdatePatch } from "./classes/messages/dropdown-update-patch";
import { SliderUpdatePatch } from "./classes/messages/slider-update-patch";
import { NavigationPatch } from "./classes/messages/navigation-patch";
import { SetCursorPatch } from "./classes/messages/set-cursor-patch";
import { NativeImageUpdatePatch } from "./classes/messages/native-image-update-patch";
import { YoutubeVideoUpdatePatch } from "./classes/messages/youtube-video-update-patch";
import { ScreenshotPatch } from "./classes/messages/screenshot-patch";
import { NativeMaskUpdatePatch } from "./classes/messages/native-mask-update-patch";
import { isIOSWebKitBrowser } from "./classes/surface-host-policy";
import { HIDDEN_TAB_FRAME_FALLBACK_MS } from "./utils/helpers";
import { browserRouteLocation, literalRouteKey, replaceCurrentRouteHistoryState, serializeRouteLocation } from "./utils/route-location";
import {normalizePath} from "./utils/navigation";
import { updateDocumentRouteMetadata } from "./utils/route-metadata";

import { StartupScheduler, StartupWork } from "./utils/startup-scheduler";
import { readStartupOptions, readLoaderOptions, type LoaderExit } from "./utils/startup-options";
import { readWheelEvents, type WheelEvents } from "./utils/input-options";
import { FrameScheduler } from "./utils/frame-scheduler";
import { CooperativeRenderScheduler, enqueueRenderTask } from "./utils/cooperative-render";
import {BackgroundAdmission} from "./utils/background-admission";
import {AdmissionGroups} from "./classes/admission-groups";

declare global { interface Window { chassis?: PaxChassisWeb; } }

export interface WebInitOptions {
    element: HTMLElement;
    cartridgeUrl: string;
    /** Application-defined bytes validated and copied at call time; maximum 64 KiB. */
    startupData?: Uint8Array;
    /** Canonical runnable root, e.g. "crate::App"; optional for a single root. */
    entry?: string;
    /** Let a full-viewport vertical root Scroller use the document. Enabled by the standalone page, off for embeds. */
    pageScroll?: boolean;
    /** Opt into page history/title ownership. Embedded regions default to false. */
    documentRouting?: boolean;
    /** Yield initial engine and native work. Defaults to web metadata, then true. A loading screen always yields. */
    yieldMount?: boolean;
    /** When a configured loading screen begins its exit; defaults to web metadata, then full_mount. */
    loaderExit?: LoaderExit;
    /** Maximum extra milliseconds for nearby WebGPU mounts after a first_viewport exit. Overrides both stages of per-route preparation. Defaults to web metadata, then 200. */
    loaderPrepHeadroomMs?: number;
    /** Wheel delivery defaults to passive. Cancellable delivery can delay native scrolling. */
    wheelEvents?: WheelEvents;
    /** Cancels startup or closes the mounted region; cleanup remains retained. */
    signal?: AbortSignal;
}

/** Owns one mounted region. `closed` observes independently driven cleanup. */
export interface MountedApp { readonly closed: Promise<void>; close(): void; request(bytes: Uint8Array): Promise<Uint8Array>; }


export type Glue = typeof import("./types/pax-cartridge") & {
    init_loading_screen?: (host: any) => Promise<any>;
    paxHasLoadingScreen?: (entry: string) => boolean;
    paxPrimeRoute?: (path: string) => void;
    paxFinishPrime?: () => void;
};
export interface ApplicationSurface extends MountedApp {
    readonly mounted: Promise<void>;
    readonly region: HTMLDivElement;
    readonly chassis: PaxChassisWeb | null;
    reveal(holdClock?: boolean): boolean;
    releasePresentationClock(): void;
    prepareLoaderExit(deadline: number): boolean;
    prepareLoaderHandoff(): boolean;
    enableInput(): boolean;
    finishLoaderExit(): void;
    publish(): boolean;
    presentationReady(): boolean;
}
export type ApplicationOptions = WebInitOptions & {
    glue: Glue; loader?: boolean; holdPresentation?: boolean;
    onMountProgress?(percent: number): void;
};
const hosts = new Set<ReturnType<typeof createApplicationHost>>();
type CartridgeLoad = {promise: Promise<Glue>; controller: AbortController; users: number; settled: boolean};
const glueLoads = new Map<string, CartridgeLoad>();
const shutdownObservers = new WeakMap<object, Set<(pending: number) => void>>();
async function loadCartridge(url: string, signal?: AbortSignal, overlap = false, initialPath?: string): Promise<Glue> {
    signal?.throwIfAborted();
    const key = new URL(`${url}.js`, document.baseURI).href;
    let load = glueLoads.get(key);
    if (!load) {
        const controller = new AbortController();
        const promise = Promise.resolve().then(async () => {
            controller.signal.throwIfAborted();
            const imported = (import(key) as Promise<Glue>).then(glue => {
                controller.signal.throwIfAborted();
                if (initialPath && glue.paxPrimeRoute) {
                    glue.paxPrimeRoute(initialPath);
                    controller.signal.addEventListener('abort', () => glue.paxFinishPrime?.(), {once: true});
                }
                return glue;
            });
            const fetchBinary = async () => {
                controller.signal.throwIfAborted();
                const response = await fetch(new URL(`${url}_bg.wasm`, document.baseURI), {signal: controller.signal});
                if (!response.ok) throw new Error(`Failed to fetch WASM binary: HTTP ${response.status}`);
                return response;
            };
            const [glue, response] = await Promise.all([imported, overlap ? fetchBinary() : imported.then(fetchBinary)]);
            controller.signal.throwIfAborted();
            await glue.default({module_or_path: response});
            const observers = new Set<(pending: number) => void>();
            shutdownObservers.set(glue, observers);
            let queued = false;
            glue.pax_set_shutdown_waker(() => {
                if (queued) return;
                queued = true;
                queueMicrotask(() => {
                    queued = false;
                    const count = glue.pax_pump_shutdowns();
                    observers.forEach(observer => observer(count));
                });
            });
            return glue;
        });
        const created: CartridgeLoad = {promise, controller, users: 0, settled: false};
        glueLoads.set(key, created);
        promise.then(() => { created.settled = true; }, () => {
            created.settled = true;
            if (glueLoads.get(key) === created) glueLoads.delete(key);
            // The import can fail while the bootstrap body is still arriving.
            controller.abort();
        });
        load = created;
    }
    if (load.controller.signal.aborted && !load.settled) {
        // wasm-bindgen's module state is shared. Never overlap a new initializer
        // with an abandoned one that may still be completing installation.
        await abortable(load.promise.catch(() => undefined), signal);
        return loadCartridge(url, signal, overlap, initialPath);
    }
    // A page can close before the queued initializer starts. Release that
    // caller synchronously so a last-owner abort prevents even the early GET.
    load.users++;
    let attached = true;
    const release = () => {
        if (!attached) return;
        attached = false;
        if (--load.users === 0 && !load.settled) load.controller.abort();
    };
    signal?.addEventListener('abort', release, {once: true});
    try { return await abortable(load.promise, signal); }
    finally {
        signal?.removeEventListener('abort', release);
        release();
    }
}

let globallySuspended = new URLSearchParams(window.location.search).get("pax_suspended") === "1";
export function setSuspended(suspended: boolean) {
    globallySuspended = suspended;
    hosts.forEach(host => host.setSuspended(suspended));
}
export async function init_web(options: WebInitOptions): Promise<MountedApp> {
    if (!(options.element instanceof HTMLElement) || options.element.ownerDocument !== document) {
        throw new Error("Pax requires an HTMLElement in the current document");
    }
    options.signal?.throwIfAborted();
    if (options.startupData !== undefined && (!(options.startupData instanceof Uint8Array) || options.startupData.byteLength > 65536)) {
        throw new Error("startupData must be Uint8Array of at most 64 KiB");
    }
    if (options.entry !== undefined && typeof options.entry !== "string") {
        throw new Error("entry must name a declared runnable root");
    }
    // Retain this snapshot through bootstrap, loader preparation and retries.
    const location = options.documentRouting ? browserRouteLocation() : undefined;
    const path = location && normalizePath(location.pathname);
    options = {...options, startupData: options.startupData?.slice(),
        ...readLoaderOptions(options.loaderExit, options.loaderPrepHeadroomMs, path),
        cartridgeUrl: new URL(options.cartridgeUrl, document.baseURI).href};
    const routePreview = path && !document.hidden && options.element.querySelector(':scope > [data-pax-route-preview]');
    const glue = await loadCartridge(options.cartridgeUrl, options.signal,
        !!routePreview || canOverlapLoaderRequests(options),
        !document.hidden && location ? literalRouteKey(location) : undefined);
    options.signal?.throwIfAborted();
    if (glue.init_loading_screen) {
        return startLoadingApplication(options, glue, createApplicationHost);
    }
    return createApplicationHost().initApplication({...options, glue}).catch(error => {
        glue.paxFinishPrime?.();
        throw error;
    });
}
export function mount(selector_or_element: string | HTMLElement, extensionlessUrl: string): Promise<MountedApp> {
    const element = typeof selector_or_element === "string" ? document.querySelector(selector_or_element) : selector_or_element;
    if (!(element instanceof HTMLElement)) return Promise.reject(new Error("Pax mount element not found"));
    return init_web({element, cartridgeUrl: extensionlessUrl, pageScroll: true, documentRouting: true});
}

const nativeMessageOwners = new WeakMap<PaxChassisWeb, (messages: any[], manager: ObjectManager) => void>();
/** Forward native messages to the host that owns this chassis. */
export function processMessages(messages: any[], chassis: PaxChassisWeb, manager: ObjectManager) {
    const process = nativeMessageOwners.get(chassis);
    if (!process) throw new Error("Pax chassis is not mounted");
    process(messages, manager);
}

function createApplicationHost() {
let objectManager = new ObjectManager(SUPPORTED_OBJECTS);
let nativePool = new NativeElementPool(objectManager);
let initializedChassis = false;
let renderLoopStarting = false;
let renderLoopStarted = false;
let frameInProgress = false;
let startupScheduler: StartupScheduler | undefined;
let startupPresented = false;
let startupRenderStarted = false;
let ordinaryRenderPending = false;
let retainOnInterruption = false;
let startupViewportPresented = false;
let startupViewportReady = false;
let startupWork: StartupWork | undefined;
let startupFeedbackFrameReady = false;
let mountYieldEnabled = false;
let presentation: WebPresentation | undefined;
let groups: AdmissionGroups | undefined;
let admission: BackgroundAdmission | undefined;
let cooperativeRender: CooperativeRenderScheduler | undefined;
let renderEpoch = 0;
let fenceRetry: {serial: bigint} | undefined;
let paintPending = false;
let hiddenTabPumpHandle: number | null = null;
let pendingAsyncInterruptFlush = false;
const frameScheduler = new FrameScheduler(globallySuspended);

/** Suspend frame updates and drawing while retaining the mounted application.
 * Hosts may call this before Wasm finishes loading. Resuming schedules one frame;
 * elapsed-time-based animations can advance to the current time on resume.
 */
function setSuspended(suspended: boolean) {
    suspended ||= liveSession?.loaderExited === true;
    if (suspended) {
        cooperativeRender?.invalidate();
        fenceRetry = undefined;
        // A quick suspend/resume can precede the next paint opportunity.
    }
    frameScheduler.setSuspended(suspended);
    if (!suspended) startupScheduler?.request();
}
let currentChassis: PaxChassisWeb | null = null;
let currentMount: Element | null = null;
let currentExtensionlessUrl: string | null = null;
let teardownEventListeners: (() => void) | null = null;
let pendingViewportResize: (() => boolean | void) | undefined;
let teardownResizeHandler: (() => void) | null = null;
let teardownHiddenTabPump: (() => void) | null = null;
let teardownRouteLocationSync: (() => void) | null = null;
let liveSession: MountSession | null = null;
const surfaceTraceEnabled = typeof window !== "undefined"
    && new URLSearchParams(window.location.search).has("pax_surface_trace");
const perfTraceEnabled = surfaceTraceEnabled
    && new URLSearchParams(window.location.search).has("pax_scroll_perf");


class MountSession implements MountedApp {
    readonly prepared: Promise<void>;
    private resolvePrepared!: () => void;
    private rejectPrepared!: (reason: unknown) => void;
    readonly mounted: Promise<void>;
    private resolveMounted!: () => void;
    private rejectMounted!: (reason: unknown) => void;
    readonly closed: Promise<void>;
    private acknowledge!: () => void;
    private closing = false;
    private starting = true;
    private presentationStarted = false;
    private clockHeld = false;
    // null still owns a speculative request, even without static artwork.
    private routePreview?: Element | null;
    private routeStage?: string;
    // A settled document needs no per-frame Router queries. Resume them on
    // navigation, including Back during a download.
    watchDocumentRoute() {
        if (this.options.documentRouting && !this.options.holdPresentation) this.routeStage = 'pending';
    }
    sampleRouteStage(chassis: PaxChassisWeb) {
        if (this.routeStage !== undefined) {
            this.routeStage = chassis.document_route_stage?.() ?? 'active';
        }
    }
    // The root can mount before the route's module has arrived. Retire
    // the static artwork only when a real frame has passed publication.
    publishRouteStage() {
        if (!this.routeStage || this.routeStage === 'pending') return;
        this.finishRoutePreview();
        if (this.region.dataset.paxLoading !== this.routeStage) {
            this.region.dataset.paxLoading = this.routeStage;
        }
        if (this.routeStage === 'active') {
            this.routeStage = undefined;
        }
    }
    finishRoutePreview() {
        if (this.routePreview === undefined) return;
        const preview = this.routePreview;
        this.routePreview = undefined;
        this.options.glue.paxFinishPrime?.();
        preview?.remove();
    }
    loaderExited = false;
    private startupFailure?: {reason: unknown};
    private abort = () => this.close();
    private pump: (() => number) | null = null;
    private ownerClosed: boolean | undefined;
    observeOwner(chassis: PaxChassisWeb) {
        this.ownerClosed = false;
        void chassis.application_closed().then(() => {
            this.ownerClosed = true;
            this.cleanupWake(this.pump?.() ?? 0);
        });
    }
    readonly region: HTMLDivElement;
    finishLoaderExit() {
        if (!this.options.loader || this.closing || this.loaderExited) return;
        // The coordinator owns this instance through handoff. A global
        // resume must only wake hosts that can still present a frame.
        this.loaderExited = true;
        setSuspended(true);
        presentation?.dispose();
        presentation = undefined;
        nativePool.presentation = undefined;
        currentChassis?.retire_loader_render_layers();
        nativePool.layers.detachCanvases();
    }
    constructor(readonly options: ApplicationOptions) {
        this.closed = new Promise(resolve => { this.acknowledge = resolve; });
        this.prepared = new Promise((resolve, reject) => {
            this.resolvePrepared = resolve; this.rejectPrepared = reject;
        });
        this.mounted = new Promise((resolve, reject) => {
            this.resolveMounted = resolve; this.rejectMounted = reject;
        });
        // Cancellation can arrive during module loading, before the caller awaits mounting.
        void this.mounted.catch(() => {});
        void this.prepared.catch(() => {});
        this.region = document.createElement("div");
        this.region.className = "pax-mount";
        this.region.tabIndex = 0;
        if (options.holdPresentation) {
            this.region.setAttribute("data-pax-preparing", "");
            this.region.inert = true;
            this.region.setAttribute("aria-hidden", "true");
        }
        options.element.appendChild(this.region);
        if (options.documentRouting && !options.holdPresentation) {
            this.watchDocumentRoute();
            this.routePreview = options.element.querySelector(':scope > [data-pax-route-preview]');
        }
        options.signal?.addEventListener("abort", this.abort, {once: true});
    }
    request(bytes: Uint8Array): Promise<Uint8Array> {
        if (this.closing || liveSession !== this || !currentChassis) return Promise.reject(new Error("application is closed"));
        if (!(bytes instanceof Uint8Array) || bytes.byteLength > 65536) return Promise.reject(new Error("request must be Uint8Array of at most 64 KiB"));
        return currentChassis.request(bytes).catch(error => { throw hostError(error); });
    }
    checkOpen() {
        if (this.startupFailure) throw this.startupFailure.reason;
        if (this.closing || this.options.signal?.aborted) throw new DOMException("Pax initialization cancelled", "AbortError");
    }
    get chassis() { return currentChassis; }
    presentationReady() {
        if (!currentChassis || this.closing) return false;
        if (startupWork?.patchesPending || !currentChassis.prepare_startup_presentation()) {
            startupViewportReady = false;
            return false;
        }
        return (!mountYieldEnabled || startupViewportReady) && nativePool.startupTextReady()
            && nativePool.startupSurfacesReady() && (presentation?.bootstrapTilesReady() ?? true);
    }
    reveal(holdClock = false) {
        this.checkOpen();
        if (!currentChassis || this.closing) return false;
        if (!this.options.holdPresentation) return true;
        if (!this.presentationReady()) return false;
        // The viewport can admit background work under an opaque loader
        // without spending the application's entrance animations.
        this.clockHeld = holdClock;
        this.options.holdPresentation = false;
        if (!startupViewportPresented) {
            startupViewportPresented = true;
            if (admission?.begin()) {
                startupPresented = true;
            } else {
                currentChassis.resume_startup_after_presentation();
                startupScheduler?.request();
            }
        }
        if (startupPresented) this.startPresentation();
        runFrame(currentChassis, this.region);
        this.region.removeAttribute("data-pax-startup");
        this.region.removeAttribute("data-pax-preparing");
        if (startupPresented) {
            startupScheduler?.dispose(); startupScheduler = undefined; startupWork = undefined;
        }
        return true;
    }
    releasePresentationClock() {
        this.checkOpen();
        this.clockHeld = false;
        if (startupPresented) this.startPresentation();
    }
    prepareLoaderExit(deadline: number) {
        return admission?.prepareLoaderExit(deadline) ?? false;
    }
    prepareLoaderHandoff() {
        return admission?.prepareLoaderHandoff() ?? false;
    }
    enableInput() {
        this.checkOpen();
        // The loader owns this handoff after its exit. Background settlement
        // must not delay input or release the application's animation clock.
        if (!currentChassis || this.options.holdPresentation) return false;
        currentChassis.finish_startup_presentation();
        admission?.enableInput();
        this.region.inert = false;
        this.region.removeAttribute("aria-hidden");
        return true;
    }
    publish() {
        if (!this.reveal()) return false;
        if (mountYieldEnabled && !startupPresented) return false;
        return this.enableInput();
    }
    private startPresentation() {
        if (this.clockHeld || this.presentationStarted) return;
        this.presentationStarted = true;
        currentChassis?.publish_application();
    }
    didPrepare() { this.resolvePrepared(); }
    didMount() {
        if (!this.closing && currentChassis) captureStartupProfile(currentChassis, this.options.loader === true);
        if (!this.options.holdPresentation) this.startPresentation();
        this.didPrepare();
        this.resolveMounted();
    }
    failStartup(error: unknown) {
        this.startupFailure = {reason: error};
        this.rejectPrepared(error); this.rejectMounted(error); this.close();
    }
    finishStartup() {
        this.starting = false;
        this.cleanupWake(this.pump?.() ?? 0);
    }
    readonly cleanupObserver = (pending: number) => this.cleanupWake(pending);
    installPump(pump: () => number) { this.pump = pump; }
    cleanupWake(pending: number) {
        if (!this.closing || this.starting || (this.ownerClosed === undefined ? pending !== 0 : !this.ownerClosed)) return;
        if (liveSession === this) liveSession = null;
        shutdownObservers.get(this.options.glue)?.delete(this.cleanupObserver);
        hosts.delete(host);
        this.acknowledge();
    }
    /** Remove only Pax's region. Idempotent and never waits on the host thread. */
    close() {
        if (this.closing) return;
        this.closing = true;
        this.rejectPrepared(new DOMException("Pax initialization cancelled", "AbortError"));
        this.rejectMounted(new DOMException("Pax initialization cancelled", "AbortError"));
        this.options.signal?.removeEventListener("abort", this.abort);
        if (liveSession === this) disposeCurrentChassis();
        this.region.remove();
        this.cleanupWake(this.pump?.() ?? 0);
    }
}

/** Explicit browser entry for one host. Held main scenes resolve at their viewport checkpoint;
 * `mounted` still observes full initialization. Other scenes resolve after mounting.
 * Rejects after starting
 * cleanup. Importing this library or a cartridge never mounts an application.
 * The caller owns the container, page layout and browser event loop.
 */
async function initApplication(options: ApplicationOptions): Promise<ApplicationSurface> {
    if (liveSession !== null) throw new Error("Pax supports one live mount; await closed before mounting another");
    if (!(options.element instanceof HTMLElement) || options.element.ownerDocument !== document) {
        throw new Error("Pax requires an HTMLElement in the current document");
    }
    const startup = readStartupOptions(options.yieldMount);
    const wheelEvents = readWheelEvents(options.wheelEvents);
    mountYieldEnabled = options.holdPresentation === true || startup.yieldMount;
    const session = new MountSession({...options, wheelEvents});
    liveSession = session;
    try {
        session.checkOpen();
        ensureInterfaceStylesheet(options.cartridgeUrl);
        await startRenderLoop(options.cartridgeUrl, session.region, session);
        session.checkOpen();
        return session;
    } catch (error) {
        session.close();
        throw hostError(error);
    } finally {
        session.finishStartup();
    }
}

function hostError(error: unknown): Error {
    return error instanceof Error ? error : new Error(String(error));
}

function withProfileMeasure<T>(name: string, fn: () => T): T {
    if (!perfTraceEnabled || typeof performance === "undefined") {
        return fn();
    }
    const start = performance.now();
    try {
        return fn();
    } finally {
        nativePool.recordSurfaceFramePhase(name, performance.now() - start);
    }
}

/** Compatibility spelling; new hosts should call init_web with explicit inputs. */
function ensureInterfaceStylesheet(extensionlessUrl: string) {
    const href = new URL("pax-interface-web.css", extensionlessUrl).href;
    let alreadyLoaded = Array.from(document.querySelectorAll('link[rel="stylesheet"]'))
        .some((link) => (link as HTMLLinkElement).href === href);
    if (alreadyLoaded) {
        return;
    }
    let link = document.createElement('link');
    link.rel = 'stylesheet';
    link.href = href;
    document.head.appendChild(link);
}

async function loadWasmModule(extensionlessUrl: string, session: MountSession): Promise<void> {
    const glue = session.options.glue;
    session.checkOpen();
    session.installPump(() => glue.pax_pump_shutdowns());
    shutdownObservers.get(glue)!.add(session.cleanupObserver);
    // The explicit Wasm entry invokes this host capability only after its typed
    // initializer succeeds. JS owns the chassis from that call onward, including
    // partial attachment failures; no GC finalizer is relied on for close.
    const initialize = session.options.loader ? glue.init_loading_screen! : glue.init_web;
    await initialize({checkOpen: () => session.checkOpen(), entry: session.options.entry, startupData: session.options.startupData, yieldMount: mountYieldEnabled, mount: (chassis: PaxChassisWeb) => {
        try { session.checkOpen(); } catch (error) { chassis.free(); throw error; }
        resetHostState();
        currentChassis = chassis;
        session.observeOwner(chassis);
        currentMount = session.region;
        currentExtensionlessUrl = extensionlessUrl;
        if (!session.options.loader) window.chassis = chassis;
        attachChassis(chassis, session.region);
        return session;
    }});
}

function resetHostState() {
    admission?.dispose(); admission = undefined;
    groups?.dispose(); groups = undefined;
    nativePool.dispose();
    startupScheduler?.dispose();
    startupScheduler = undefined;
    startupWork = undefined;
    objectManager = new ObjectManager(SUPPORTED_OBJECTS);
    nativePool = new NativeElementPool(objectManager);
    initializedChassis = false;
    frameInProgress = false;
    pendingAsyncInterruptFlush = false;
}

function disposeCurrentChassis() {
    fenceRetry = undefined;
    paintPending = false;
    admission?.dispose(); admission = undefined;
    startupScheduler?.dispose();
    startupScheduler = undefined;
    startupWork = undefined;
    currentMount?.removeAttribute("data-pax-startup");
    const chassis = currentChassis;
    if (chassis) nativeMessageOwners.delete(chassis);
    liveSession?.finishRoutePreview();
    // Revoke routing before running disposers, which can trigger host callbacks.
    currentChassis = null;
    currentMount = null;
    if (window.chassis === chassis) delete window.chassis;
    const disposers = [() => frameScheduler.clear(), teardownHiddenTabPump,
        teardownRouteLocationSync, teardownResizeHandler, teardownEventListeners,
        () => chassis?.set_surface_ready_callback(undefined),
        () => { cooperativeRender?.dispose(); cooperativeRender = undefined; },
        () => {
            if (presentation) presentation.dispose();
            else groups?.dispose();
            presentation = undefined;
            groups = undefined;
        },
        () => nativePool.dispose(), () => chassis?.free()];
    teardownHiddenTabPump = teardownRouteLocationSync = teardownResizeHandler = teardownEventListeners = null;
    renderLoopStarted = renderLoopStarting = initializedChassis = frameInProgress = pendingAsyncInterruptFlush = false;
    for (const dispose of disposers) {
        try { dispose?.(); } catch (error) { console.error("Pax host disposal failed", error); }
    }
}

async function startRenderLoop(extensionlessUrl: string, mount: Element, session: MountSession) {
    renderLoopStarting = true;
    void preloadManifestFonts(new URL(extensionlessUrl, document.baseURI).href);
    await loadWasmModule(extensionlessUrl, session);
    session.checkOpen();
    renderLoopStarted = true;
    renderLoopStarting = false;
    const chassis = currentChassis!;
    runFrame(chassis, mount);
    frameScheduler.schedule(() => renderLoop(chassis, mount));
    if (!mountYieldEnabled) session.didMount();
    await (session.options.holdPresentation && !session.options.loader ? session.prepared : session.mounted);
    session.checkOpen();
}

// A first-viewport handoff enables input before the mounted promise
// settles. A failed grant must reject it even on a later host task.
function failBackgroundMount(error: unknown) {
    if (!liveSession || !admission?.mounting) throw error;
    liveSession.failStartup(error);
}

function attachChassis(chassis: PaxChassisWeb, mount: Element) {
    chassis.enable_native_staging();
    groups = new AdmissionGroups(chassis, nativePool);
    if (!liveSession?.options.loader && chassis.web_submission_fence() !== undefined) {
        presentation = new WebPresentation(mount, chassis, messages => processMessages(messages, chassis, objectManager),
            () => nativePool.presentationCoverage(), () => nativePool.displayedScrollOffsets(), groups, nativePool,
            () => admission?.activeScroll ? (admission.mounting ? 'mounting' : 'mounted') : undefined,
            () => retryAfterFence(chassis, mount));
        nativePool.presentation = presentation;
        if (liveSession?.options.holdPresentation && liveSession.options.loaderExit === 'first_viewport') {
            admission = new BackgroundAdmission(chassis, mount, job => {
                if (frameInProgress || ordinaryRenderPending || frameScheduler.suspended || chassis !== currentChassis
                    || (presentation?.hasPendingFrame && !presentation.awaitingFence)) return;
                frameInProgress = true;
                try { job(); }
                catch (error) { failBackgroundMount(error); }
                finally { finishEngineTurn(chassis, mount); }
            }, presentation.supportsGpuTileCopies);
            nativePool.idleBeforeScroll = () => admission?.idleBeforeScroll === true || admission?.preparingLoader === true;
            nativePool.onPageMotion = () => admission?.observePageMotion();
            nativePool.onScrollMotion = admission.observeScrollMotion;
            nativePool.onAdmissionScroll = (id, foreground) => {
                if (admission?.observedScroll(id, foreground)) nativePool.onAdmissionScroll = undefined;
            };
        }
    }
    nativeMessageOwners.set(chassis, (messages, manager) => {
        if (presentation) presentation.receive(messages);
        else processMessages(messages, chassis, manager);
    });
    startupPresented = false;
    startupRenderStarted = false;
    ordinaryRenderPending = false;
    startupViewportPresented = false;
    startupViewportReady = false;
    startupFeedbackFrameReady = false;
    if (chassis.startup_pending()) mount.setAttribute("data-pax-startup", "");
    startupScheduler?.dispose();
    const work = new StartupWork(
        () => chassis.prepare_startup_presentation(),
        budget => {
            const [messages, report] = withProfileMeasure("startupService", () => chassis.service_startup(budget));
            if (report.mount_percent != null) liveSession?.options.onMountProgress?.(report.mount_percent);
            if (perfTraceEnabled) {
                nativePool.recordSurfaceFramePhase(`startup.${report.longest_unit}`, report.longest_unit_ms);
            }
            return messages;
        },
        message => processMessage(message, chassis, objectManager),
    );
    startupWork = chassis.startup_pending() ? work : undefined;
    startupScheduler = startupWork ? new StartupScheduler(() => {
        // Renderer acknowledgements can wake the host while a checkpoint is
        // already settled. Preserve its quiet frame and capture continuation.
        if (!work.patchesPending && chassis.prepare_startup_presentation()) return false;
        frameInProgress = true;
        startupFeedbackFrameReady = false;
        try {
            if (sharedWorkBudget.remaining <= 0) {
                requestPreparationFrame(() => startupScheduler?.request());
                return false;
            }
            startupViewportReady = false;
            startupRenderStarted = false;
            return sharedWorkBudget.run(4, budget => withProfileMeasure("startupSlice", () => work.service(budget)));
        } catch (error) {
            liveSession?.failStartup(error);
            return false;
        } finally {
            frameInProgress = false;
            pendingAsyncInterruptFlush = false;
        }
    }, () => !frameScheduler.suspended && chassis === currentChassis && mount === currentMount) : undefined;

    let propertyWakeQueued = false;
    chassis.set_property_waker(() => {
        if (propertyWakeQueued) return;
        propertyWakeQueued = true;
        queueMicrotask(() => {
            propertyWakeQueued = false;
            if (chassis !== currentChassis || mount !== currentMount || !chassis.has_pending_properties()) return;
            requestFrameFlush(chassis, mount);
        });
    });
    nativePool.attach(chassis, mount, liveSession?.options.pageScroll ?? false, liveSession?.options.cartridgeUrl);
    if (presentation) presentation.observeTile = nativePool.tileObserver;
    {
        let preparedBehindEpoch = -1;
        const pump = new CooperativeRenderScheduler(fromFrame => {
            const scrolling = admission?.useScrollAllowance;
            const workBudget = scrolling ? sharedWorkBudget.scrolling : sharedWorkBudget;
            let start = surfaceTraceEnabled ? performance.now() : 0;
            const recordService = surfaceTraceEnabled ? (report: object) => nativePool.recordRenderWork(
                {...report, host:{fromFrame, epoch:renderEpoch, remainingMs:workBudget.remaining}},
                performance.now()-start) : undefined;
            // Share the ordinary frame's engine-entry guard. A synchronous host
            // callback must not start a tick while a continuation owns Rust borrows.
            if (!fromFrame) frameInProgress = true;
            try {
                if (presentation?.hasPendingFrame) {
                    // A ready, unpublished frame still goes first. Once its
                    // pixels are on display, a capacity wake can also prepare
                    // an incoming tile while the host waits for paint.
                    const fence = presentation.pendingFence;
                    if (!fromFrame && fence !== undefined && preparedBehindEpoch !== renderEpoch
                        && workBudget.remaining >= 1
                        && !chassis.has_pending_properties() && chassis.render_work_is_settled()) {
                        const incoming = !admission?.idleBeforeScroll && chassis.can_prepare_incoming_surface();
                        if (!(incoming && presentation.awaitingPaint) && chassis.web_submission_complete(fence)) {
                            return {pending: false, blocked: true};
                        }
                        preparedBehindEpoch = renderEpoch;
                        const report = workBudget.run(incoming ? 3 : 1, budget => chassis.service_render_work(budget));
                        recordService?.({...report, preparing_behind_submission: true});
                    }
                    return {pending: false, blocked: true};
                }
                const canPublishFirst = fromFrame && !paintPending && admission?.canPublishFirst;
                if (canPublishFirst && presentation?.hasPendingPageFill && !pendingViewportResize
                    && !pendingAsyncInterruptFlush && workBudget.remaining >= 1) {
                    workBudget.run(1, () => presentation?.publishFirstPageTiles());
                }
                if (workBudget.remaining <= 0) {
                    // Do not measure/replan surfaces when this turn cannot draw.
                    // The next admitted turn still observes current input before
                    // selecting work. A new frame must retain its tick hold until
                    // classification; a warm-only continuation must not add one.
                    if (fromFrame) ordinaryRenderPending = true;
                    recordService?.({pending:true,
                        allowance_exhausted:true, blocker:'shared_frame_allowance'});
                    return {pending: true, allowance_exhausted: true};
                }
                // Keep demand current without invoking application scroll
                // handlers just before drawing the settled scene. Ordinary
                // frames publish the latest observations before ticking.
                if (!fromFrame) {
                    nativePool.observeFrameInputs();
                    if (surfaceTraceEnabled) nativePool.recordSurfaceFramePhase(
                        "continuation.input", performance.now() - start);
                    if (chassis.has_pending_properties() || !chassis.render_work_is_settled()) {
                        const report = {pending:false, blocked:true, blocker:'host_input_requires_settlement'};
                        recordService?.(report);
                        return report;
                    }
                    nativePool.syncRenderSurfaceLayouts(true);
                }
                const firstPublication = canPublishFirst && ordinaryRenderPending && presentation?.requestFirstPublication();
                // An observed burst can spend the ordinary four milliseconds
                // on adjacent tiles, without extending or resetting that budget.
                const incoming = presentation?.batchIncoming === true;
                const extend = (!admission?.mounting || scrolling) && workBudget.remaining > 3
                    && (chassis.can_prepare_incoming_surface() || (scrolling && presentation?.supportsGpuTileCopies));
                const drawLimit = incoming ? Math.min(4, workBudget.remaining) : extend ? workBudget.remaining : 3;
                const report = workBudget.run(drawLimit, budget => {
                    const draw = () => budget >= 2 && admission?.followScrollEdge && chassis.service_scroll_render_work
                        ? chassis.service_scroll_render_work(budget)
                        : chassis.service_render_work(budget);
                    return presentation && (!admission?.mounting || incoming)
                        ? presentation.renderBatch(draw, incoming) : draw();
                });
                ordinaryRenderPending = report.visible_pending && (!report.blocked || !!presentation);
                if (ordinaryRenderPending && presentation && !report.blocker && !retainOnInterruption) {
                    // If this settled draw is dirty on re-entry, it changed between host turns.
                    retainOnInterruption = chassis.render_work_is_settled();
                }
                if (presentation && !report.visible_pending && !report.blocker) {
                    ordinaryRenderPending = !presentation.settled(!paintPending);
                    // A continuation can seal before this refresh's mount grant.
                    // Serving it may make the fence retry eligible immediately.
                    if (!ordinaryRenderPending) {
                        admission?.afterSubmission(presentation.pendingFence, () => presentation?.pendingFence);
                    }
                    // A fast scroll can replace the required leases before the
                    // next refresh. Recheck this submission on completion while
                    // it can still publish against the current browser view.
                    if (!ordinaryRenderPending && !paintPending && presentation.canRetryBeforePaint
                        && !admission?.idleBeforeScroll && chassis.can_prepare_incoming_surface()) {
                        retryAfterFence(chassis, mount);
                    }
                } else if (presentation && report.preparation?.visible_wait) {
                    // The engine still owns first paint. Let the lease monitor
                    // attribute a persistent wait even before the next seal.
                    nativePool.startupSurfacesReady(report.preparation.visible_wait);
                }
                if (!report.visible_pending && !report.blocker && (!presentation || !presentation.hasPendingFrame)) {
                    liveSession?.publishRouteStage();
                }
                recordService?.(report);
                // A loader tick or the next scroll position can replace a
                // queued first draw. Once the visible batch owns its snapshots
                // and fence, use this epoch's remaining allowance for its successor.
                // A newly visible snapshot can publish synchronously. The next
                // tile still has this grant's remaining time, once per epoch.
                const afterFirst = firstPublication && presentation?.awaitingPaint && admission?.canPublishFirst
                    && !pendingViewportResize && !chassis.startup_input_pending();
                if ((admission?.canPrepareAfterSnapshot || afterFirst) && !ordinaryRenderPending && presentation?.pendingFence !== undefined
                    && report.pending && !report.blocked && !report.blocker && !report.allowance_exhausted
                    && preparedBehindEpoch !== renderEpoch && workBudget.remaining >= 1
                    && !chassis.has_pending_properties() && chassis.render_work_is_settled()) {
                    preparedBehindEpoch = renderEpoch;
                    if (recordService) start = performance.now();
                    const next = workBudget.run(3, budget => chassis.service_render_work(budget));
                    recordService?.({...next, preparing_behind_submission: true});
                }
                return report;
            } catch (error) {
                if (fromFrame) throw error;
                failBackgroundMount(error);
                return {pending: false};
            } finally {
                if (!fromFrame) finishEngineTurn(chassis, mount);
            }
        }, () => !frameScheduler.suspended && chassis === currentChassis && mount === currentMount,
        undefined, surfaceTraceEnabled ? ms => nativePool.recordSurfaceFramePhase("continuation.host_wait", ms) : undefined);
        cooperativeRender = pump;
        const wake = () => {
            nativePool.recordSurfaceCompletionRequest(pump.request());
        };
        chassis.set_surface_ready_callback(wake);
        nativePool.setSurfaceWorkWake(wake);
    }
    nativePool.setPostAsyncInterruptFlush(() => requestFrameFlush(chassis, mount));
    initializeChassis(chassis, mount);
    ensureHiddenTabPump(chassis, mount);
    chassis.activate_application();
    startupScheduler?.request();
}

function initializeChassis(chassis: PaxChassisWeb, mount: Element) {
    if (initializedChassis) {
        return;
    }
    chassis.interrupt({
        "BrowserConfig": {
            "allow_scroller_vector_layers": true,
            "allow_nested_scroller_vector_layers": true,
        },
    }, []);
    let syncRouteLocation = () => {
        let url = browserRouteLocation();
        if (liveSession?.options.documentRouting) {
            liveSession.watchDocumentRoute();
            replaceCurrentRouteHistoryState(url);
        }
        chassis.interrupt({
            "RouteChange": serializeRouteLocation(url),
        }, []);
        if (liveSession?.options.documentRouting) void updateDocumentRouteMetadata(url);
    };
    window.addEventListener("popstate", syncRouteLocation);
    window.addEventListener("hashchange", syncRouteLocation);
    teardownRouteLocationSync = () => {
        window.removeEventListener("popstate", syncRouteLocation);
        window.removeEventListener("hashchange", syncRouteLocation);
    };
    syncRouteLocation();
    let lastViewportWidth = -1;
    let lastViewportHeight = -1;
    let lastViewportScale = 0;
    let measureViewport = () => {
        let mountElement = mount as HTMLElement;
        let rect = mountElement.getBoundingClientRect();
        let width = rect.width;
        // A delegated mount is as tall as the article, even after a window resize.
        let height = nativePool.hasActivePageScrollDelegation() ? window.innerHeight : rect.height;
        return { width, height };
    };
    const applyResize = () => {
        // Use the layout viewport as the authoritative app size. Do not relayout the entire scene
        // during iOS Safari toolbar collapse: delegated page scroll should reveal more of the page
        // through the browser-owned visual viewport, not by continuously changing engine layout.
        let { width, height } = measureViewport();
        if (!Number.isFinite(width) || !Number.isFinite(height) || width < 0 || height < 0) return;
        if (
            nativePool.hasActivePageScrollDelegation()
            && isIOSWebKitBrowser()
            && Math.abs(width - lastViewportWidth) <= 0.5
            && Math.abs(height - lastViewportHeight) > 0.5
        ) {
            // iOS Safari reports toolbar collapse as a height-only resize. If we relay that into
            // engine viewport changes while the root scroller is delegated to page scroll, the
            // scene relayout snaps the scroller back to an earlier position mid-gesture.
            return;
        }
        if (Math.abs(width - lastViewportWidth) <= 0.5 && Math.abs(height - lastViewportHeight) <= 0.5) {
            // A growing article can notify ResizeObserver without changing its
            // delegated viewport. Only exact matches preserve a loader grant.
            return width === lastViewportWidth && height === lastViewportHeight
                && lastViewportScale === window.devicePixelRatio;
        }
        lastViewportScale = window.devicePixelRatio;
        lastViewportWidth = width;
        lastViewportHeight = height;
        nativePool.setLayoutViewport(width, height);
        cooperativeRender?.invalidate();
        chassis.interrupt({
            "ViewportResize": {
                "width": width,
                "height": height,
            },
        }, undefined);
    };
    // Resolve responsive control flow once per admitted scene. While its
    // pixels are pending, repeated viewport changes only replace the sample.
    const resizeHandler = () => {
        if (chassis !== currentChassis || mount !== currentMount) return;
        // A collapsed layout can have no drawable tile to finish. Its first
        // positive size must be able to wake the renderer that admission awaits.
        if (lastViewportWidth > 0 && lastViewportHeight > 0
            && presentation && (ordinaryRenderPending || presentation.hasPendingFrame)) {
            pendingViewportResize = applyResize;
        } else {
            pendingViewportResize = undefined;
            applyResize();
        }
    };
    window.addEventListener('resize', resizeHandler);
    let resizeObserver = typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => {
            resizeHandler();
        });
    resizeObserver?.observe(mount);
    teardownResizeHandler = () => {
        pendingViewportResize = undefined;
        window.removeEventListener('resize', resizeHandler);
        resizeObserver?.disconnect();
    };
    // Initialize viewport-dependent layout before the first engine tick so native/scroller hosts do
    // not bootstrap against a transient 0x0 viewport.
    resizeHandler();
    teardownEventListeners = setupEventListeners(chassis, mount as HTMLElement, {
        navigate: messages => processMessages(messages, chassis, objectManager),
        passive: liveSession?.options.wheelEvents !== 'cancellable',
        nativeScrollIntent: (target, x, y) => {
            if (!presentation?.hasQueuedScrollCommands) return;
            const id = nativePool.nativeScrollerForTarget(target);
            if (id !== undefined) presentation.nativeScrollIntent(id, x, y);
        },
        pageScrollDelegated: () => nativePool.hasActivePageScrollDelegation(),
        record: perfTraceEnabled ? sample => nativePool.recordWheelInput(sample) : undefined,
    });
    initializedChassis = true;
}

function ensureHiddenTabPump(chassis: PaxChassisWeb, mount: Element) {
    if (hiddenTabPumpHandle !== null) {
        return;
    }

    // Background tabs can throttle requestAnimationFrame heavily enough that designtime websocket
    // requests appear to hang. Keep a lightweight timer-driven pump alive so `pax dev` stays
    // responsive even when the inspected tab is not frontmost.
    const pumpHiddenFrame = () => {
        if (!document.hidden) {
            return;
        }
        // The timer owns hidden progress. A throttled completion task can
        // otherwise survive the entire hidden interval and run after resume.
        fenceRetry = undefined;
        renderEpoch = (renderEpoch + 1) >>> 0;
        requestFrameFlush(chassis, mount);
    };
    const wakeHiddenFrame = () => {
        if (!document.hidden) {
            return;
        }
        requestFrameFlush(chassis, mount);
    };

    document.addEventListener("visibilitychange", pumpHiddenFrame);
    window.addEventListener("pax-designtime-wakeup", wakeHiddenFrame);
    hiddenTabPumpHandle = window.setInterval(pumpHiddenFrame, HIDDEN_TAB_FRAME_FALLBACK_MS);
    teardownHiddenTabPump = () => {
        document.removeEventListener("visibilitychange", pumpHiddenFrame);
        window.removeEventListener("pax-designtime-wakeup", wakeHiddenFrame);
        if (hiddenTabPumpHandle !== null) {
            clearInterval(hiddenTabPumpHandle);
            hiddenTabPumpHandle = null;
        }
    };
}

function requestFrameFlush(chassis: PaxChassisWeb, mount: Element) {
    if (chassis !== currentChassis || mount !== currentMount) {
        return;
    }
    if (frameInProgress) {
        pendingAsyncInterruptFlush = true;
        return;
    }
    if (startupWork && !startupPresented) {
        startupScheduler?.request();
        // Hidden browsers may suspend rAF entirely. The timer pump must also
        // advance measurement/publication after the mounting queue settles.
        if (document.hidden) runFrame(chassis, mount);
    } else if (mountYieldEnabled && !document.hidden) {
        frameScheduler.schedule(() => renderLoop(chassis, mount));
    } else {
        runFrame(chassis, mount);
    }
}

// After the coordinated first reveal, native leaves can appear progressively.
// Keep the last canvas presentation while feedback settles. Capturing here would
// bypass both the native measurement gate and cooperative rendering's budget.
function progressStartupFrame(chassis: PaxChassisWeb, mount: Element) {
    if (!startupViewportPresented) return;
    frameInProgress = true;
    try {
        nativePool.finishTextFrame();
        mount.removeAttribute("data-pax-startup");
    } catch (error) {
        liveSession?.failStartup(error);
    } finally {
        frameInProgress = false;
        if (pendingAsyncInterruptFlush) {
            pendingAsyncInterruptFlush = false;
            requestFrameFlush(chassis, mount);
        }
    }
}

function runStartupFrame(chassis: PaxChassisWeb, mount: Element) {
    // Loader exit can release input while the mount continuation still owns
    // the frame loop. Drain in order without running an ordinary animation tick.
    frameInProgress = true;
    try {
        if (chassis.startup_input_pending()) chassis.replay_startup_input();
    } finally {
        finishEngineTurn(chassis, mount);
    }
    nativePool.sampleFrameInputs();
    if (startupWork?.patchesPending || !chassis.prepare_startup_presentation()) {
        startupViewportReady = false;
        startupRenderStarted = false;
        startupFeedbackFrameReady = false;
        startupScheduler?.request();
        progressStartupFrame(chassis, mount);
        return;
    }
    const complete = !chassis.startup_pending();
    const first = !startupViewportPresented;
    // Every checkpoint settles native feedback before admitting more mounts.
    // Already-published text can still progress while the canvas keeps its last
    // settled presentation; ordinary ticks and the init Promise wait for full
    // completion. Input can already be live after the loader's exit.
    if (!nativePool.startupTextReady()) {
        startupViewportReady = false;
        startupFeedbackFrameReady = false;
        progressStartupFrame(chassis, mount);
        return;
    }
    // ResizeObserver follows rAF. Allow another layout opportunity and
    // revalidate engine readiness after the latest native measurement.
    if (!startupFeedbackFrameReady) {
        startupViewportReady = false;
        startupFeedbackFrameReady = true;
        progressStartupFrame(chassis, mount);
        return;
    }
    if (!chassis.accept_startup_measurements()) {
        startupFeedbackFrameReady = false;
        startupScheduler?.request();
        return;
    }
    frameInProgress = true;
    try {
        initializeChassis(chassis, mount);
        withProfileMeasure("startupPresentation", () => {
            nativePool.syncRenderSurfaceLayouts();
            let visibleRenderPending = false;
            const cooperative = !first || liveSession?.options.holdPresentation;
            if (cooperative) {
                if (startupRenderStarted) chassis.continue_render_work(renderEpoch);
                else { chassis.begin_render_work(renderEpoch); startupRenderStarted = true; }
                visibleRenderPending = sharedWorkBudget.remaining <= 0 || sharedWorkBudget.run(3,
                    budget => chassis.service_render_work(budget)).visible_pending;
            } else { chassis.render(); }
            // After reveal, feedback checkpoints get the same bounded capture
            // and submission gate before the parked background queue resumes.
            if (cooperative && (visibleRenderPending || !nativePool.startupSurfacesReady()
                || presentation?.bootstrapTilesReady() === false)) return;
            // Readiness describes the current viewport, not just its first paint.
            // A late measurement can invalidate a fully mounted but still held loader.
            if (liveSession?.options.holdPresentation) startupViewportReady = true;
            if (first && liveSession?.options.holdPresentation) {
                // Do not admit the deferred tree while first-viewport capture or
                // asynchronous surface submission is still outstanding.
                nativePool.finishTextFrame('startup-settled');
                liveSession.didPrepare();
                if (!complete && !liveSession.options.loader) return;
            }
            mount.removeAttribute("data-pax-startup");
            nativePool.finishTextFrame('startup-settled');
            startupViewportPresented = true;
            chassis.resume_startup_after_presentation();
            if (complete) {
                startupPresented = true;
                chassis.finish_startup_presentation();
                if (!liveSession?.options.holdPresentation) {
                    startupScheduler?.dispose();
                    startupScheduler = undefined;
                    startupWork = undefined;
                }
                liveSession?.didMount();
            } else {
                startupFeedbackFrameReady = false;
                startupScheduler?.request();
            }
        });
    } catch (error) {
        liveSession?.failStartup(error);
    } finally {
        frameInProgress = false;
        if (pendingAsyncInterruptFlush) {
            pendingAsyncInterruptFlush = false;
            requestFrameFlush(chassis, mount);
        }
    }
}

// Retry a late submission, or a ready successor held back so the last pose
// can paint. Each retry needs a refresh, uses its remaining budget and goes
// through ordinary publication before sampling at most one successor.
function retryAfterFence(chassis: PaxChassisWeb, mount: Element) {
    const fence = presentation?.pendingFence;
    if (!mountYieldEnabled || document.hidden || fence === undefined || fence === fenceRetry?.serial) return;
    if (admission && !admission.canRetrySubmission) return;
    const retry = {serial: fence};
    fenceRetry = retry;
    nativePool.publicationCapture?.fenceRetry(retry, 'requested');
    const check = () => {
        if (chassis !== currentChassis || mount !== currentMount) return;
        if (fenceRetry !== retry) {
            nativePool.publicationCapture?.fenceRetry(retry, 'superseded');
            return;
        }
        fenceRetry = undefined;
        if (document.hidden || frameScheduler.suspended || frameInProgress || paintPending ||
            presentation?.pendingFence !== fence || !chassis.web_submission_complete(fence)
            || (admission && !admission.canRetrySubmission)) {
            nativePool.publicationCapture?.fenceRetry(retry, 'held');
            return;
        }
        nativePool.publicationCapture?.fenceRetry(retry, 'checking');
        runFrame(chassis, mount, false, true);
    };
    if (chassis.web_submission_complete(fence)) {
        nativePool.publicationCapture?.fenceRetry(retry, 'ready');
        enqueueRenderTask(check);
    } else if (!chassis.wake_on_web_submission(fence, () => {
        nativePool.publicationCapture?.fenceRetry(retry, 'woken');
        enqueueRenderTask(check);
    })) {
        nativePool.publicationCapture?.fenceRetry(retry, 'unavailable');
        fenceRetry = undefined;
    }
}

function runFrame(chassis: PaxChassisWeb, mount: Element, refresh = false, fromFence = false) {
    if (frameScheduler.suspended || frameInProgress || chassis !== currentChassis || mount !== currentMount) {
        return;
    }
    if (mountYieldEnabled && !startupPresented) {
        runStartupFrame(chassis, mount);
        return;
    }
    const finishBackgroundMount = () => {
        if (admission?.finishIf(() => nativePool.startupTextReady() && nativePool.startupSurfacesReady()
            && chassis.render_work_is_settled() && !chassis.has_pending_properties())) {
            nativePool.onAdmissionScroll = undefined;
            nativePool.onPageMotion = undefined;
            liveSession?.didMount();
        }
    };
    if (!presentation?.hasPendingFrame) finishBackgroundMount();
    if (liveSession?.options.holdPresentation) {
        if ((mountYieldEnabled && !startupViewportReady) || !chassis.prepare_startup_presentation() || startupWork?.patchesPending) {
            startupPresented = false;
            runStartupFrame(chassis, mount);
        }
        return;
    }
    const protectPaint = refresh && paintPending;
    // Once retained, the native batch, hits and tile scenes no longer need
    // the live tree. Partial submissions can use the same bounded wait as
    // a GPU fence. A repair or a frame still being drawn cannot.
    const prepareBehindRetainedFrame = () => {
        if (refresh && !ordinaryRenderPending && presentation?.hasRetainedFrame && !presentation.awaitingFence) {
            admission?.waitingForSubmission();
        }
    };
    frameInProgress = true;
    try {
        if (refresh) admission?.prepareLoaderFrame();
        // Preserve the published pose through paint. A sealed successor can
        // lend its detached grant. An unfinished one can use this refresh's
        // drawing allowance while settled() still guards publication.
        if (protectPaint && (presentation?.hasPendingFrame || !ordinaryRenderPending)) {
            if (presentation?.awaitingFence) {
                admission?.waitingForSubmission();
                retryAfterFence(chassis, mount);
            } else prepareBehindRetainedFrame();
            return;
        }
        nativePool.beginTraceFrame(renderEpoch);
        initializeChassis(chassis, mount);
        const workBudget = admission?.useScrollAllowance ? sharedWorkBudget.scrolling : sharedWorkBudget;
        const retainVisibleFrame = (frame: WebPresentation) => workBudget.remaining > 0 &&
            workBudget.run(3, () => frame.retain());
        let retainNextPose = false;
        let finishOpenFirst = false;
        let publishedFence: bigint | undefined;
        let loaderResize: typeof pendingViewportResize;
        if (presentation?.hasPendingFrame) {
            const retained = presentation.hasRetainedFrame;
            nativePool.observeFrameInputs();
            // Publication itself can apply a scroll command after this sample.
            const canRepaint = (admission?.returnRepaintPending || admission?.loaderRepaintPending)
                && !presentation.hasQueuedScrollCommands;
            const alreadyPublished = presentation.awaitingPaint;
            const fence = presentation.pendingFence;
            // Only detached, previously submitted work. Recheck live surface layouts
            // and all publication conditions after any mounting hooks have run.
            if (refresh && !fromFence && !ordinaryRenderPending && !pendingViewportResize
                && !retained && !presentation.awaitingPaint && fence !== undefined) {
                admission?.beforeSealedPublication(fence);
            }
            const published = fromFence && !ordinaryRenderPending && !pendingViewportResize && !admission?.mounting
                && chassis.can_prepare_incoming_surface() && nativePool.canDeferSurfaceCapacity()
                && presentation.tryPublishSubmitted();
            if (!published) nativePool.syncRenderSurfaceLayouts(true);
            if (!published && !presentation.publish(() => workBudget.remaining > 0 &&
                workBudget.run(3, budget => chassis.submit_retained_frame(budget)))) {
                if (presentation.hasPendingFrame) {
                    if (presentation.awaitingFence) {
                        if (fence === undefined) admission?.afterSubmission(presentation.pendingFence, () => presentation?.pendingFence, retained);
                        else admission?.waitingForSubmission();
                        if (refresh) retryAfterFence(chassis, mount);
                    } else prepareBehindRetainedFrame();
                    return;
                }
                fenceRetry = undefined;
                // A surface changed after submission. Repair the same revision.
                ordinaryRenderPending = true;
                if (fromFence) {
                    // The discarded submission never published. A repair can
                    // publish immediately, so give it a foreground turn.
                    cooperativeRender?.invalidate();
                    return;
                }
            } else {
                publishedFence = fence;
                liveSession?.publishRouteStage();
                fenceRetry = undefined;
                // The displayed revision is complete. A nearby repaint joins
                // the next ordinary draw and shares its fence and input checks.
                if (canRepaint && refresh && !fromFence && !ordinaryRenderPending
                    && !pendingAsyncInterruptFlush && !presentation.hasPendingFrame) {
                    if (!pendingViewportResize) {
                        // An immediate publication predates this refresh's layout
                        // sync. A new tile may now be waiting on its first draw.
                        admission?.afterPublication(alreadyPublished ? () => nativePool.startupSurfacesReady() : undefined);
                    } else if (admission?.loaderRepaintPending && nativePool.hasActivePageScrollDelegation()) {
                        loaderResize = pendingViewportResize;
                    }
                }
                if (fromFence) paintPending = true;
                // Chaining visible-only snapshots can starve nearby decoded
                // images. Give ordinary drawing a turn after publication when
                // it can prepare those tiles behind the next snapshot.
                retainNextPose = retained && !admission?.canPrepareAfterSnapshot && !chassis.render_work_is_settled();
                // A continuously animating scene can already have another fence
                // by the next frame entry. Observe completion at publication.
                finishBackgroundMount();
                // A spare draw after immediate publication can enter view
                // before the next tick. Finish that pose while it still
                // matches the live layout. Keep ordinaryRenderPending clear
                // so the pump cannot chain another spare draw from this one.
                finishOpenFirst = alreadyPublished && refresh && !fromFence && !paintPending
                    && !ordinaryRenderPending && !pendingViewportResize && !pendingAsyncInterruptFlush
                    && presentation.hasUnsealedTiles && workBudget.remaining >= 1 && !!admission?.canPublishFirst
                    && chassis.supports_early_first_publication?.() === true
                    && !presentation.hasQueuedScrollCommands && !chassis.startup_input_pending()
                    && !chassis.has_pending_properties() && chassis.render_work_is_settled()
                    && presentation.requestFirstPublication();
            }
        }
        const textAfterDraw = presentation?.tracksGroups ? 'remaining' : 'all';
        if (ordinaryRenderPending || finishOpenFirst) {
            if (presentation) {
                nativePool.observeFrameInputs();
                nativePool.syncRenderSurfaceLayouts(true);
                const canSettle = presentation.canSettleFeedback();
                if (canSettle && presentation.tracksGroups) {
                    // Opening a group dirties its real occlusion and drawing.
                    // The existing feedback pass below settles the same pose.
                    const released = nativePool.finishTextFrame('parked');
                    if (released) presentation.advanceGroups(released);
                }
                if (chassis.render_work_is_settled()) {
                    chassis.continue_render_work(renderEpoch);
                } else {
                    // A drawing hook or new input can invalidate geometry while a
                    // revision is incomplete. Reconcile the same animation sample.
                    if (!canSettle) return;
                    presentation.receiveSettled(chassis.settle_render_feedback());
                    nativePool.syncRenderSurfaceLayouts();
                    chassis.begin_render_work(renderEpoch);
                    // Give feedback raised by drawing a normal repair. Repeated
                    // repairs, or an update after a settled yield, can starve a pose.
                    if (retainOnInterruption && retainVisibleFrame(presentation)) {
                        ordinaryRenderPending = false;
                        nativePool.finishTextFrame(textAfterDraw);
                        prepareBehindRetainedFrame();
                        return;
                    }
                    retainOnInterruption = true;
                }
                cooperativeRender!.beginFrame();
                if (protectPaint && presentation.awaitingFence) retryAfterFence(chassis, mount);
                // A settled draw still gives text its normal paint opportunity
                // when backpressure prevented the early parked-text pass.
                nativePool.finishTextFrame(canSettle ? textAfterDraw : 'all');
                return;
            }
            nativePool.sampleFrameInputs();
            if (!chassis.has_pending_properties() && chassis.render_work_is_settled()) {
                // Finish required visible drawing before another tick invalidates
                // its setup. Optional warm work must not freeze the frame clock.
                // New input/property work still takes ordinary settlement below.
                nativePool.syncRenderSurfaceLayouts(true);
                if (!chassis.has_pending_properties() && chassis.render_work_is_settled()) {
                    chassis.continue_render_work(renderEpoch);
                    cooperativeRender!.beginFrame();
                    nativePool.finishTextFrame();
                    return;
                }
            }
        }
        withProfileMeasure("renderLoopFrame", () => {
            const resize = pendingViewportResize;
            const unchanged = resize?.();
            pendingViewportResize = undefined;
            // Resolve this publication only, using the existing pre-tick measurement.
            if (unchanged && resize === loaderResize && admission?.loaderRepaintPending
                && presentation && !presentation.hasPendingFrame && !presentation.hasQueuedScrollCommands
                && !pendingAsyncInterruptFlush && !chassis.startup_input_pending()
                && nativePool.hasActivePageScrollDelegation()) {
                admission.afterPublication(() => nativePool.startupSurfacesReady());
            }
            if (chassis.startup_input_pending()) chassis.replay_startup_input();
            nativePool.sampleFrameInputs();
            admission?.beforeTick(publishedFence);
            const foregroundStart = admission ? performance.now() : 0;
            if (presentation?.tracksGroups) {
                // Let this tick settle a newly ready group before recording its artwork.
                nativePool.finishTextFrame('parked');
                presentation.advanceGroups();
            } else if (!presentation) {
                groups?.advance([]);
            }
            const mountBudget = Math.min(2, workBudget.remaining);
            const messages = withProfileMeasure("tick", () => {
                if (!perfTraceEnabled) return chassis.tick(mountBudget);
                const [messages, phases, compositing, input] = chassis.tick_profiled(mountBudget);
                for (const [name, duration] of phases) nativePool.recordSurfaceFramePhase(`tick.${name}`, duration);
                nativePool.recordSurfaceCompositing(compositing, phases);
                nativePool.recordInputQueryWork(input);
                return messages;
            });
            liveSession?.sampleRouteStage(chassis);
            sharedWorkBudget.charge(chassis.deferred_mount_elapsed_ms(), mountBudget, workBudget);
            withProfileMeasure("processMessages", () => {
                if (presentation) presentation.receiveSettled(messages);
                else processMessages(messages, chassis, objectManager);
            });
            withProfileMeasure("syncRenderSurfaceLayoutsPhase", () => {
                nativePool.syncRenderSurfaceLayouts();
            });
            admission?.afterTick(performance.now() - foregroundStart);
            // draw canvas elements
            withProfileMeasure("render", () => {
                ordinaryRenderPending = false;
                // A retained frame submits visible tiles only. Recheck the newly
                // installed layout so a chain of snapshots cannot starve an
                // incoming tile. Repeated interruptions can still retain this pose.
                if (retainNextPose && (chassis.can_prepare_incoming_surface() || chassis.resume_shelf_drawing?.())) {
                    retainNextPose = false;
                }
                retainOnInterruption = retainNextPose;
                chassis.begin_render_work(renderEpoch);
                if (!retainNextPose || !presentation || !retainVisibleFrame(presentation)) cooperativeRender!.beginFrame();
            });
            nativePool.finishTextFrame(textAfterDraw);
        });
        prepareBehindRetainedFrame();
    } catch (error) {
        failBackgroundMount(error);
    } finally {
        if (protectPaint) paintPending = false;
        finishEngineTurn(chassis, mount);
    }
}

function finishEngineTurn(chassis: PaxChassisWeb, mount: Element) {
    presentation?.finishTurn();
    frameInProgress = false;
    if (pendingAsyncInterruptFlush && chassis === currentChassis && mount === currentMount) {
        pendingAsyncInterruptFlush = false;
        queueMicrotask(() => requestFrameFlush(chassis, mount));
    }
}

function renderLoop (chassis: PaxChassisWeb, mount: Element) {
    if (chassis !== currentChassis || mount !== currentMount) {
        return;
    }
    initializeChassis(chassis, mount);
    renderEpoch = (renderEpoch + 1) >>> 0;
    const now = Number(document.timeline.currentTime ?? performance.now());
    admission?.frame(renderEpoch, now);
    nativePool.advanceAutoScroll(now);
    runFrame(chassis, mount, true);

    if (chassis !== currentChassis || mount !== currentMount) {
        return;
    }
    frameScheduler.schedule(() => renderLoop(chassis, mount));
}


function processMessages(messages: any[], chassis: PaxChassisWeb, objectManager: ObjectManager) {
    // Native patches can change ancestor clipping/placement without changing a
    // Rust tile-plan generation. No DOM observation survives application patches.
    nativePool.invalidateSurfaceHostObservation();
    // A direct (non-fenced) renderer applies patches and its visibility
    // snapshot in this task. A reveal can have no new native patches.
    const hidden = !presentation ? groups?.snapshot(messages) : undefined;
    if (messages.length === 0) {
        if (hidden) groups?.publish(hidden);
        return;
    }
    const profile = perfTraceEnabled ? new NativeMessageProfile() : undefined;
    nativePool.withScrollCommandBatch(() => {
        for (const message of messages) {
            const started = profile ? performance.now() : 0;
            processMessage(message, chassis, objectManager);
            if (profile) profile.record(Object.keys(message)[0] ?? 'unknown', performance.now() - started);
        }
    });
    if (hidden) groups?.publish(hidden);
    if (profile) nativePool.recordNativeMessageBatch(profile.snapshot());
}

function processMessage(unwrapped_msg: any, chassis: PaxChassisWeb, objectManager: ObjectManager) {
    // Startup drains individual messages instead of the ordinary frame batch.
    nativePool.invalidateSurfaceHostObservation();
    if(unwrapped_msg["ShrinkLayersTo"] !== undefined) {
        let layers_needed = unwrapped_msg["ShrinkLayersTo"];
        nativePool.layers.shrinkTo(layers_needed);
    } else if(unwrapped_msg["NativeMaskUpdate"]) {
        let msg = unwrapped_msg["NativeMaskUpdate"];
        let patch: NativeMaskUpdatePatch = objectManager.getFromPool(NATIVE_MASK_UPDATE_PATCH);
        patch.fromPatch(msg);
        nativePool.nativeMaskUpdate(patch);
    } else if(unwrapped_msg["ButtonCreate"]) {
        let msg = unwrapped_msg["ButtonCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.buttonCreate(patch);
    } else if (unwrapped_msg["ButtonUpdate"]){
        let msg = unwrapped_msg["ButtonUpdate"]
        let patch: ButtonUpdatePatch = objectManager.getFromPool(BUTTON_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg, nativePool.registeredFontFaces);
        nativePool.buttonUpdate(patch);
    }else if (unwrapped_msg["ButtonDelete"]) {
        let msg = unwrapped_msg["ButtonDelete"];
        nativePool.buttonDelete(msg)
    } else if(unwrapped_msg["PhotoPickerCreate"]) {
        let msg = unwrapped_msg["PhotoPickerCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.photoPickerCreate(patch);
    } else if (unwrapped_msg["PhotoPickerUpdate"]){
        let msg = unwrapped_msg["PhotoPickerUpdate"]
        let patch: PhotoPickerUpdatePatch = objectManager.getFromPool(PHOTO_PICKER_UPDATE_PATCH);
        patch.fromPatch(msg);
        nativePool.photoPickerUpdate(patch);
    }else if (unwrapped_msg["PhotoPickerDelete"]) {
        let msg = unwrapped_msg["PhotoPickerDelete"];
        nativePool.photoPickerDelete(msg)
    } else if(unwrapped_msg["SliderCreate"]) {
        let msg = unwrapped_msg["SliderCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.sliderCreate(patch);
    } else if (unwrapped_msg["SliderUpdate"]){
        let msg = unwrapped_msg["SliderUpdate"]
        let patch: SliderUpdatePatch = objectManager.getFromPool(SLIDER_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg);
        nativePool.sliderUpdate(patch);
    }else if (unwrapped_msg["SliderDelete"]) {
        let msg = unwrapped_msg["SliderDelete"];
        nativePool.sliderDelete(msg)
    }else if(unwrapped_msg["CheckboxCreate"]) {
        let msg = unwrapped_msg["CheckboxCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.checkboxCreate(patch);
    } else if (unwrapped_msg["CheckboxUpdate"]){
        let msg = unwrapped_msg["CheckboxUpdate"]
        let patch: CheckboxUpdatePatch = objectManager.getFromPool(CHECKBOX_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg);
        nativePool.checkboxUpdate(patch);
    }else if (unwrapped_msg["CheckboxDelete"]) {
        let msg = unwrapped_msg["CheckboxDelete"];
        nativePool.checkboxDelete(msg)
    } else if(unwrapped_msg["TextboxCreate"]) {
        let msg = unwrapped_msg["TextboxCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.textboxCreate(patch);
    } else if (unwrapped_msg["TextboxUpdate"]){
        let msg = unwrapped_msg["TextboxUpdate"]
        let patch: TextboxUpdatePatch = objectManager.getFromPool(TEXTBOX_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg, nativePool.registeredFontFaces);
        nativePool.textboxUpdate(patch);
    }else if (unwrapped_msg["TextboxDelete"]) {
        let msg = unwrapped_msg["TextboxDelete"];
        nativePool.textboxDelete(msg)
    }else if(unwrapped_msg["RadioListCreate"]) {
        let msg = unwrapped_msg["RadioListCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.radioListCreate(patch);
    } else if (unwrapped_msg["RadioListUpdate"]){
        let msg = unwrapped_msg["RadioListUpdate"]
        let patch: RadioListUpdatePatch = objectManager.getFromPool(RADIO_LIST_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg, nativePool.registeredFontFaces);
        nativePool.radioListUpdate(patch);
    }else if (unwrapped_msg["RadioListDelete"]) {
        let msg = unwrapped_msg["RadioListDelete"];
        nativePool.radioListDelete(msg)
    } else if(unwrapped_msg["DropdownCreate"]) {
        let msg = unwrapped_msg["DropdownCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.dropdownCreate(patch);
    } else if (unwrapped_msg["DropdownUpdate"]){
        let msg = unwrapped_msg["DropdownUpdate"]
        let patch: DropdownUpdatePatch = objectManager.getFromPool(DROPDOWN_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg, nativePool.registeredFontFaces);
        nativePool.dropdownUpdate(patch);
    } else if (unwrapped_msg["DropdownDelete"]) {
        let msg = unwrapped_msg["DropdownDelete"];
        nativePool.dropdownDelete(msg)
    } else if(unwrapped_msg["TextCreate"]) {
        let msg = unwrapped_msg["TextCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.textCreate(patch);
    } else if (unwrapped_msg["TextUpdate"]){
        let msg = unwrapped_msg["TextUpdate"]
        let patch: TextUpdatePatch = objectManager.getFromPool(TEXT_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg, nativePool.registeredFontFaces);
        nativePool.textUpdate(patch);
    }else if (unwrapped_msg["TextDelete"]) {
        let msg = unwrapped_msg["TextDelete"];
        nativePool.textDelete(msg)
    }  else if(unwrapped_msg["NativeImageCreate"]) {
        let msg = unwrapped_msg["NativeImageCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.nativeImageCreate(patch);
    } else if (unwrapped_msg["NativeImageUpdate"]){
        let msg = unwrapped_msg["NativeImageUpdate"]
        let patch: NativeImageUpdatePatch = objectManager.getFromPool(NATIVE_IMAGE_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg);
        nativePool.nativeImageUpdate(patch);
    }else if (unwrapped_msg["NativeImageDelete"]) {
        let msg = unwrapped_msg["NativeImageDelete"];
        nativePool.nativeImageDelete(msg)
    } else if (unwrapped_msg["CompositorSurfaceCreate"]) {
        const patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(unwrapped_msg["CompositorSurfaceCreate"]);
        nativePool.compositorSurfaceCreate(patch);
    } else if (unwrapped_msg["CompositorSurfaceUpdate"]) {
        nativePool.compositorSurfaceUpdate(unwrapped_msg["CompositorSurfaceUpdate"]);
    } else if (unwrapped_msg["CompositorSurfaceDelete"] !== undefined) {
        nativePool.compositorSurfaceDelete(unwrapped_msg["CompositorSurfaceDelete"]);
    } else if (unwrapped_msg["NativeVideoCreate"]) {
        const patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(unwrapped_msg["NativeVideoCreate"]);
        nativePool.nativeVideoCreate(patch);
    } else if (unwrapped_msg["NativeVideoUpdate"]) {
        nativePool.nativeVideoUpdate(unwrapped_msg["NativeVideoUpdate"]);
    } else if (unwrapped_msg["NativeVideoDelete"] !== undefined) {
        nativePool.nativeVideoDelete(unwrapped_msg["NativeVideoDelete"]);
    }else if(unwrapped_msg["YoutubeVideoCreate"]) {
        let msg = unwrapped_msg["YoutubeVideoCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.youtubeVideoCreate(patch);
    } else if (unwrapped_msg["YoutubeVideoUpdate"]){
        let msg = unwrapped_msg["YoutubeVideoUpdate"]
        let patch: YoutubeVideoUpdatePatch = objectManager.getFromPool(NATIVE_IMAGE_UPDATE_PATCH, objectManager);
        patch.fromPatch(msg);
        nativePool.youtubeVideoUpdate(patch);
    }else if (unwrapped_msg["YoutubeVideoDelete"]) {
        let msg = unwrapped_msg["YoutubeVideoDelete"];
        nativePool.youtubeVideoDelete(msg)
    } else if(unwrapped_msg["FrameCreate"]) {
        let msg = unwrapped_msg["FrameCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.frameCreate(patch);
    }else if (unwrapped_msg["FrameUpdate"]){
        let msg = unwrapped_msg["FrameUpdate"]
        let patch: FrameUpdatePatch = objectManager.getFromPool(FRAME_UPDATE_PATCH);
        patch.fromPatch(msg);
        nativePool.frameUpdate(patch);
    }else if (unwrapped_msg["FrameDelete"]) {
        let msg = unwrapped_msg["FrameDelete"];
        nativePool.frameDelete(msg)
    } else if (unwrapped_msg["WheelRegionsUpdate"]) {
        nativePool.wheelRegionsUpdate(unwrapped_msg["WheelRegionsUpdate"]);
    } else if(unwrapped_msg["EventBlockerCreate"]) {
        let msg = unwrapped_msg["EventBlockerCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.eventBlockerCreate(patch);
    } else if (unwrapped_msg["EventBlockerUpdate"]){
        let msg = unwrapped_msg["EventBlockerUpdate"]
        let patch: EventBlockerUpdatePatch = objectManager.getFromPool(EVENT_BLOCKER_UPDATE_PATCH);
        patch.fromPatch(msg);
        nativePool.eventBlockerUpdate(patch);
    } else if (unwrapped_msg["EventBlockerDelete"]) {
        let msg = unwrapped_msg["EventBlockerDelete"];
        nativePool.eventBlockerDelete(msg)
    } else if (unwrapped_msg["MeshLoad"]) {
        const {request, path} = unwrapped_msg["MeshLoad"];
        void nativePool.loadMesh(request, path);
    } else if (unwrapped_msg["MeshCancel"] !== undefined) {
        nativePool.cancelMesh(unwrapped_msg["MeshCancel"]);
    } else if (unwrapped_msg["ImageLoad"]){
        let msg = unwrapped_msg["ImageLoad"];
        let patch: ImageLoadPatch = objectManager.getFromPool(IMAGE_LOAD_PATCH);
        patch.fromPatch(msg);
        let imagePool = nativePool;
        queueMicrotask(() => {
            void imagePool.imageLoad(patch, chassis).catch((error) => {
                console.warn(`Failed to load Pax image "${patch.path ?? ""}"`, error);
            });
        });
    }else if(unwrapped_msg["ScrollerCreate"]) {
        let msg = unwrapped_msg["ScrollerCreate"]
        let patch: AnyCreatePatch = objectManager.getFromPool(ANY_CREATE_PATCH);
        patch.fromPatch(msg);
        nativePool.scrollerCreate(patch);
    } else if (unwrapped_msg["ScrollerUpdate"]){
        let msg = unwrapped_msg["ScrollerUpdate"]
        let patch : ScrollerUpdatePatch = objectManager.getFromPool(SCROLLER_UPDATE_PATCH);
        patch.fromPatch(msg);
        nativePool.scrollerUpdate(patch);
    } else if (unwrapped_msg["ScrollerDelete"]) {
        let msg = unwrapped_msg["ScrollerDelete"];
        nativePool.scrollerDelete(msg)
    } else if (unwrapped_msg["Navigate"]) {
        let msg = unwrapped_msg["Navigate"];
        let patch : NavigationPatch = objectManager.getFromPool(NAVIGATION_PATCH);
        patch.fromPatch(msg);
        if (liveSession?.options.documentRouting) nativePool.navigate(patch, () => liveSession?.watchDocumentRoute());
        else currentMount?.dispatchEvent(new CustomEvent("pax-navigate", {detail: {url: patch.url, target: patch.target}, bubbles: true}));
    } else if (unwrapped_msg["SetCursor"]) {
        let msg = unwrapped_msg["SetCursor"];
        let patch : SetCursorPatch = objectManager.getFromPool(SET_CURSOR_PATCH);
        patch.fromPatch(msg);
        nativePool.setCursor(patch)
    } else if (unwrapped_msg["Screenshot"]) {
        let msg = unwrapped_msg["Screenshot"];
        let patch: ScreenshotPatch = objectManager.getFromPool(SCREENSHOT_PATCH);
        patch.fromPatch(msg);
        nativePool.screenshot(patch, chassis);
    }
}

    const host = {initApplication, setSuspended};
    hosts.add(host);
    return host;
}
