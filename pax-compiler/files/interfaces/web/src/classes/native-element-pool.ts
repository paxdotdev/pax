import {InitialTextPresentation} from "./initial-text-presentation";
import {nativeWorldTransform, setNativeSurface} from './native-placement';
import {WheelRegions, WheelRegionsPatch} from './wheel-regions';
import {BUTTON_CLASS, BUTTON_TEXT_CONTAINER_CLASS,
    NATIVE_LEAF_CLASS, CHECKBOX_CLASS, RADIO_LIST_CLASS, SCROLLER_CONTAINER,
    CANVAS_CLASS, NATIVE_OVERLAY_CLASS, INNER_PANE} from "../utils/constants";
import {AnyCreatePatch} from "./messages/any-create-patch";
import snarkdown from 'snarkdown';
import {TextUpdatePatch} from "./messages/text-update-patch";
import {FrameUpdatePatch} from "./messages/frame-update-patch";
import {createInlineFrame, localPreview, presentInlineFrame} from "./inline-frame";
import {ScrollerUpdatePatch} from "./messages/scroller-update-patch";
import {ButtonUpdatePatch} from "./messages/button-update-patch";
import {PhotoPickerUpdatePatch} from "./messages/photo-picker-update-patch";
import {ImageLoadPatch} from "./messages/image-load-patch";
import {ImageLoader} from "./image-loader";
import {MeshLoader} from "./mesh-loader";
import {Layer} from "./layer";
import {ContainerStyle, RenderLayerManager, requiresWebkitSvgReferenceFallback, setLeafLocalOpacity} from "./render-layer-context";
import {ObjectManager} from "../pools/object-manager";
import {
    IMAGE,
    INPUT,
    BUTTON,
    DIV,
    RENDER_LAYER_MANAGER,
    SELECT,
    YOUTUBE_VIDEO,
    YOUTUBE_VIDEO_UPDATE_PATCH
} from "../pools/supported-objects";
import {
    HIDDEN_TAB_FRAME_FALLBACK_MS,
    packAffineCoeffsIntoMatrix3DString,
    readImageToByteBuffer,
    waitForDocumentFrame,
} from "../utils/helpers";
import {
    ColorGroup,
    TextStyle,
    getRegisteredFontCssText,
    getAlignItems,
    getJustifyContent,
    getTextAlign,
    syncRegisteredFontsToDocument,
    waitForRegisteredFonts,
} from "./text";
import type {PaxChassisWeb, InputQueryWork} from "../types/pax-chassis-web";
import { CheckboxUpdatePatch } from "./messages/checkbox-update-patch";

import { TextboxUpdatePatch } from "./messages/textbox-update-patch";
import { RadioListUpdatePatch } from "./messages/radio-list-update-patch";
import { DropdownUpdatePatch } from "./messages/dropdown-update-patch";
import { SliderUpdatePatch } from "./messages/slider-update-patch";
import { EventBlockerUpdatePatch } from "./messages/event-blocker-update-patch";
import { NavigationPatch } from "./messages/navigation-patch";
import { navigateBrowser } from "../utils/navigation";
import { NativeImageUpdatePatch } from "./messages/native-image-update-patch";
import { CompositorSurface, type CompositorSurfacePatch } from "./compositor-surface";
import { NativeVideo, type NativeVideoPatch } from "./native-video";
import { YoutubeVideoUpdatePatch } from "./messages/youtube-video-update-patch";
import { SetCursorPatch } from "./messages/set-cursor-patch";
import { ScreenshotPatch } from "./messages/screenshot-patch";
import { NativeMaskUpdatePatch } from "./messages/native-mask-update-patch";

import html2canvas from 'html2canvas';
import {
    canvasPlanSignature,
    isIOSWebKitBrowser,
} from "./surface-host-policy";
import type { LayerCanvasPlan } from "./surface-host-policy";
import { CanvasPool } from "./canvas-pool";
import { SurfaceCoordinator } from "./surface-coordinator";
import { SurfaceTrace } from "./surface-trace";
import { materializeSurfaceSchedule } from "./surface-scheduler";
import type {WebPresentation} from './web-presentation';
import type { SurfaceCandidate } from "./surface-scheduler";
import { serializeRouteLocation } from "../utils/route-location";

const SCREENSHOT_FONT_STYLE_ATTRIBUTE = 'data-pax-screenshot-font-style';
const SCROLLER_CHROME_STYLE_ATTRIBUTE = 'data-pax-scroller-chrome-style';
const SCREENSHOT_OVERLAY_BLACK = '#000000';
const SCREENSHOT_OVERLAY_WHITE = '#ffffff';
const HOST_ROW_WIDTH = 41;
// Missing rectangles encode zero coverage, including on a reused observation.
const EMPTY_COVERAGE: [number, number, number, number] = [0, 0, 0, 0];

function hasFixedTextBoxAndContent(node: HTMLElement): boolean {
    return node.style.width.endsWith('px') && node.style.height.endsWith('px')
        && 'paxRenderedContentSignature' in (node.firstChild as HTMLElement).dataset;
}

type TextboxElement = HTMLInputElement | HTMLTextAreaElement;
type TextboxEdit = {revision: number; composing: boolean; deferred?: string; listeners: AbortController};
const textboxEdits = new WeakMap<TextboxElement, TextboxEdit>();

function applyTextboxValue(textbox: TextboxElement, text: string) {
    if (textbox.value === text) return;
    const focused = textbox.ownerDocument.activeElement === textbox;
    const start = textbox.selectionStart;
    const end = textbox.selectionEnd;
    const direction = textbox.selectionDirection;
    textbox.value = text;
    if (focused && start != null && end != null) {
        textbox.setSelectionRange(start, end, direction ?? undefined);
    }
}

export class NativeElementPool {
    idleBeforeScroll?: () => boolean;
    presentation?: Pick<WebPresentation, 'hasPublished' | 'displayedCell' | 'selectDisplayedCells'
        | 'displayedTileReferences' | 'observePageScroll' | 'observeScrollMotion' | 'incomingContentSize'>;
    private canvases: Map<string, HTMLCanvasElement>;
    private surfaceCoordinator?: SurfaceCoordinator;
    private surfaceTrace?: SurfaceTrace;
    private meshLoader?: MeshLoader;
    private imageLoader?: ImageLoader;
    private admittedPlans = new Map<number, LayerCanvasPlan>();
    private lastAdmissionSignature?: string;
    private layerCanvasPlanCache = new Map<number, LayerCanvasPlan | null>();
    private layerCanvasBasisCache = new Map<number, string>();
    layers: RenderLayerManager;
    private nodesLookup = new Map<number, HTMLElement>();
    private compositorSurfaces = new Map<number, CompositorSurface>();
    private nativeVideos = new Map<number, NativeVideo>();
    private wheelRegions?: WheelRegions;
    private scrollerHosts = new Map<number, ScrollerDomHosts>();
    private scrollerMeasurementStates = new Map<number, ScrollerMeasurementState>();
    private presentationRecords = new Map<number, PresentationRecord>();
    private pendingScrollerUpdates = new Map<number, PendingScrollerUpdate>();
    private batchingScrollCommands = false;
    private batchScrollCommands = new Map<number, {x?: number; y?: number; beforeLayout?: ScrollerMeasurement}>();
    private surfaceHostObservation?: {
        candidates: Map<number, ScrollerWarmCandidate>;
        geometry: string[];
        rows: Float64Array;
        viewport: number[];
        viewportKey: string;
    };
    // Requests plan reconciliation, not blanket renderer invalidation. The
    // coordinator compares installed assignments to notify only changed layers.
    private surfacePlanPending = false;
    private surfaceCapacityPending = false;
    private surfaceAdmissionComplete = false;
    private canvasOwners?: (number | null)[];
    private lastLayerCanvasPlanGeneration?: number;
    private lastLayerCanvasPlanDevicePixelRatio?: number;
    private lastSurfacePolicyRevision?: number;
    private chassis?: PaxChassisWeb;
    private mount?: HTMLElement;
    private activePageScrollScrollerId?: number;
    private layoutViewport?: {width: number; height: number};
    private presentedPageScrollY?: number;
    private publishedPageViewport?: {
        width: number; height: number; offsetX: number; offsetY: number; scrollX: number; scrollY: number;
    };
    private pageSnapHost?: HTMLDivElement;
    private pageSnapOwnerScrollerId?: number;
    private pageScrollActivityListenersInstalled = false;
    private readonly pageScrollActivityListener: (event: Event) => void;
    private postAsyncInterruptFlush?: () => void;
    private surfaceWorkWake?: () => void;
    private objectManager: ObjectManager;
    private resizeObserver: ResizeObserver;
    private textFlushQueued = false;
    private textStates = new Map<number, InitialTextPresentation>();
    private pendingFocus?: Map<number, () => void>;
    textFeedbackRevision = 0;
    private textLayoutValidFrom = 0;
    coherentInitialText = false;
    get synchronousFrameMasks() { return !requiresWebkitSvgReferenceFallback(); }
    private pendingTextPresentation = new Map<number, InitialTextPresentation>();
    registeredFontFaces: Set<string>;
    private canvasPool?: CanvasPool;

    constructor(objectManager: ObjectManager) {
        this.objectManager = objectManager;
        this.canvases = new Map();
        this.layers = objectManager.getFromPool(RENDER_LAYER_MANAGER, objectManager);
        this.registeredFontFaces = new Set<string>();
        this.pageScrollActivityListener = event => {
            if (this.activePageScrollScrollerId == null) {
                return;
            }
            this.activateScrollerMeasurement(this.activePageScrollScrollerId);
            if (event.type === "scroll") this.observeHostScroll(this.activePageScrollScrollerId);
        };
        this.resizeObserver = new ResizeObserver(entries => {
            if (!this.chassis) return;
            const resizeRequests = [];
            // A measurement received behind a GPU fence belongs to a later scene.
            const feedbackRevision = ++this.textFeedbackRevision;
            this.invalidateSurfaceHostObservation();
            for (const entry of entries) {
                const node = entry.target as HTMLElement;
                const id = Number(node.getAttribute("pax_id"));
                const state = this.textStates.get(id);
                // Fallback metrics still settle hidden layout while fonts load.
                if (!state || this.nodesLookup.get(id) !== node) continue;
                const {width, height} = entry.contentRect;
                // A revised intrinsic row can move other leaves behind a held
                // frame. Their earlier first-paint receipts then need a newer pose.
                if (state.previouslyMeasured) this.textLayoutValidFrom = feedbackRevision;
                const generation = state.measuredSize(feedbackRevision);
                if (generation != null) {
                    this.chassis.interrupt({TextMeasurementResponse: {id, generation, width, height}}, undefined);
                } else {
                    // Browser edits and later font/size changes can arrive without
                    // a new engine request; preserve their resize feedback.
                    resizeRequests.push({id, width, height});
                }
            }
            if (resizeRequests.length) {
                this.chassis.interrupt({ChassisResizeRequestCollection: resizeRequests}, undefined);
            }
            this.recordMeasuredTextLayout(feedbackRevision);
            this.requestTextFrame();
        });
    }

    // Many labels share a font promise. Their readiness callbacks must trigger
    // one layout pass, not one synchronous engine tick per label.
    private requestTextFrame() {
        if (this.textFlushQueued) return;
        this.textFlushQueued = true;
        const chassis = this.chassis;
        queueMicrotask(() => {
            if (this.chassis !== chassis) return;
            this.textFlushQueued = false;
            this.postAsyncInterruptFlush?.();
        });
    }

    private allowPageScroll = false;
    private devicePixelRatio = 1;

    private syncBackingDensity() {
        const observedRatio = window.devicePixelRatio ?? 1;
        if (this.chassis && observedRatio !== this.devicePixelRatio) {
            this.devicePixelRatio = this.chassis.observe_device_pixel_ratio(observedRatio);
        }
        this.layers.updateMaskPixelRatio(Math.max(1, this.devicePixelRatio));
    }

    attach(chassis: PaxChassisWeb, mount: Element, allowPageScroll = false, cartridgeUrl = document.baseURI){
        this.allowPageScroll = allowPageScroll;
        this.chassis = chassis;
        this.syncBackingDensity();
        this.mount = mount instanceof HTMLElement ? mount : undefined;
        if (this.mount && new URLSearchParams(window.location.search).has('pax_surface_trace')) {
            this.surfaceTrace = new SurfaceTrace(this.mount, 2048, id => chassis.inspect_node?.(id),
                new URLSearchParams(window.location.search).get('pax_work_profile') === '1' ? {
                    begin: () => chassis.begin_work_profile?.() ?? false,
                    take: () => chassis.take_work_profile?.() ?? null,
                } : undefined, chassis.start_selection_capture ? {
                    start: at => chassis.start_selection_capture!(at, 0),
                    frame: epoch => chassis.selection_observation!(epoch),
                    stop: () => chassis.finish_selection_capture!(),
                } : undefined);
        }
        this.meshLoader = new MeshLoader(cartridgeUrl, (request, bytes, error) => {
            chassis.interrupt({MeshLoaded: {request, error}}, bytes);
            this.postAsyncInterruptFlush?.();
        });
        this.imageLoader = new ImageLoader({
            loaded: path => chassis.image_loaded(path),
            decode: (path, signal) => {
                // Preserve the canvas loader's existing app-relative asset contract.
                const pathname = new URL(document.baseURI).pathname;
                const base = pathname.substring(0, pathname.lastIndexOf('/') + 1);
                return readImageToByteBuffer((base + path).replace('//', '/'), signal);
            },
            complete: (path, image, ids) => {
                chassis.image_load_complete(path, image.width, image.height, image.pixels, new Uint32Array(ids));
                this.postAsyncInterruptFlush?.();
            },
            ready: ids => { chassis.image_ready(new Uint32Array(ids)); },
            trace: this.surfaceTrace?.record.bind(this.surfaceTrace),
        });
        injectScrollerChromeCss(mount.ownerDocument ?? document);
        this.canvasPool = new CanvasPool(
            this.objectManager,
            browserCanvasPoolBudget(),
            () => this.surfaceCapacityAvailable(),
        );
        this.canvasPool.attach(mount);
        this.layers.attach(mount, this.canvases, this.canvasPool);
    }

    setPostAsyncInterruptFlush(callback: (() => void) | undefined) {
        this.postAsyncInterruptFlush = callback;
    }

    setSurfaceWorkWake(callback: (() => void) | undefined) {
        this.surfaceWorkWake = callback;
    }

    requeueLostSurface(canvas: HTMLCanvasElement) {
        if (this.canvases.get(canvas.id) !== canvas) return;
        // Clearing the receipt blocks publication. Reconcile the lease even
        // when the viewport and admission ranks remain unchanged.
        Layer.invalidateSnapshot(canvas);
        this.surfacePlanPending = true;
        this.surfaceWorkWake?.();
    }

    private surfaceCapacityAvailable() {
        if (this.chassis == null) return;
        // A released lease changes allocation capacity, not application state.
        // The surface pump reconciles current demand without advancing a tick.
        this.surfaceCapacityPending = true;
        this.surfaceWorkWake?.();
    }

    // Called after sampling the browser offsets. A released lease only adds
    // capacity. If the last plan covered the view, its retry can run after
    // publication, during this turn's normal post-tick layout.
    canDeferSurfaceCapacity() {
        if (!this.surfaceCapacityPending || !this.surfaceAdmissionComplete || this.surfacePlanPending
            || !this.surfaceHostObservation || this.surfaceHostObservation.viewportKey !== this.surfaceHostViewportKey()
            || this.devicePixelRatio !== (window.devicePixelRatio ?? 1)
            || this.lastLayerCanvasPlanDevicePixelRatio !== this.devicePixelRatio
            || this.lastLayerCanvasPlanGeneration !== this.chassis?.layer_canvas_plan_generation()
            || this.lastSurfacePolicyRevision !== (this.chassis?.surface_policy_revision?.() ?? 0)) return false;
        for (const plan of this.layerCanvasPlanCache.values()) if (plan?.densityPending) return false;
        return this.surfaceCoordinator?.collectBackingMismatchLayers().size === 0;
    }

    dispose() {
        this.pendingFocus?.clear();
        // Clearing an application can fire change on the focused field
        // synchronously, just as deleting an individual textbox can.
        for (const leaf of this.nodesLookup.values()) {
            textboxEdits.get(leaf.firstChild as TextboxElement)?.listeners.abort();
        }
        // The host frees the chassis even if a DOM disposer throws. Revoke
        // measurements and asynchronous callbacks before detaching any nodes.
        this.chassis = undefined;
        this.postAsyncInterruptFlush = undefined;
        this.surfaceWorkWake = undefined;
        this.textStates.clear();
        this.resizeObserver.disconnect();
        this.surfaceTrace?.dispose();
        this.surfaceTrace = undefined;
        this.imageLoader?.dispose();
        this.imageLoader = undefined;
        this.meshLoader?.dispose();
        this.meshLoader = undefined;
        if (this.activePageScrollScrollerId != null) {
            let leaf = this.nodesLookup.get(this.activePageScrollScrollerId);
            let state = this.scrollerMeasurementStates.get(this.activePageScrollScrollerId);
            if (leaf != null && state != null) {
                this.setPageScrollDelegation(
                    this.activePageScrollScrollerId,
                    leaf,
                    state,
                    false,
                    0,
                    0,
                    0,
                    0,
                    0,
                );
            } else {
                this.activePageScrollScrollerId = undefined;
                this.uninstallPageScrollActivityListeners();
                this.setDocumentPageScrollMode(false);
            }
        } else {
            this.uninstallPageScrollActivityListeners();
            this.setDocumentPageScrollMode(false);
        }

        this.layers.disposeMaskImages();
        for (const video of this.nativeVideos.values()) video.dispose();
        this.nativeVideos.clear();
        this.compositorSurfaces.clear();
        this.wheelRegions?.dispose();
        this.wheelRegions = undefined;
        if (this.mount != null) {
            this.mount.innerHTML = "";
        }

        this.canvases.clear();
        this.presentation = undefined;
        this.onScrollMotion = undefined;
        this.surfaceCoordinator = undefined;
        this.admittedPlans.clear();
        this.lastAdmissionSignature = undefined;
        this.layerCanvasPlanCache.clear();
        this.nodesLookup.clear();
        this.textFlushQueued = false;
        this.pendingTextPresentation.clear();
        this.scrollerHosts.clear();
        this.scrollerMeasurementStates.clear();
        this.presentationRecords.clear();
        this.pendingScrollerUpdates.clear();
        this.invalidateSurfaceHostObservation();
        this.surfacePlanPending = false;
        this.surfaceCapacityPending = false;
        this.surfaceAdmissionComplete = false;
        this.canvasOwners = undefined;
        this.lastLayerCanvasPlanGeneration = undefined;
        this.lastLayerCanvasPlanDevicePixelRatio = undefined;
        this.devicePixelRatio = 1;
        this.layoutViewport = undefined;
        this.publishedPageViewport = undefined;
        this.presentedPageScrollY = undefined;
        this.activePageScrollScrollerId = undefined;
        this.pageSnapHost = undefined;
        this.pageSnapOwnerScrollerId = undefined;
        this.mount = undefined;
        this.canvasPool = undefined;
    }

    hasActivePageScrollDelegation() {
        return this.activePageScrollScrollerId != null;
    }

    setLayoutViewport(width: number, height: number) {
        this.layoutViewport = {width, height};
    }

    sampleFrameInputs() {
        this.syncDelegatedPageScrollViewport();
        this.observeScrollerPositions();
        // A continuation may have observed the last movement and then marked
        // the host idle. Publication must not depend on activity or movement
        // since the last observation; lastSent still owns deduplication.
        this.scrollerMeasurementStates.forEach((state, id) => {
            if (state.awaitingInitialConfiguration) return;
            this.emitScrollerPosition(id, {
                scrollX: state.lastMeasuredScrollX,
                scrollY: state.lastMeasuredScrollY,
                presentationScrollX: state.lastMeasuredPresentationScrollX,
                presentationScrollY: state.lastMeasuredPresentationScrollY,
            }, state);
        });
    }

    /** Refresh presentation demand without publishing reactive application input. */
    observeFrameInputs() {
        this.syncDelegatedPageScrollViewport(false);
        this.observeScrollerPositions();
    }

    onAdmissionScroll?: (id: number, foreground: boolean) => void;
    onPageMotion?: () => void;
    onScrollMotion?: (id: number, dx: number, dy: number, delegated: boolean) => void;

    nativeScrollerForTarget(target: EventTarget | null): number | undefined {
        const leaf = target instanceof Element ? target.closest(`.${SCROLLER_CONTAINER}`) : null;
        // A gesture over a fixed sibling can also supersede a queued page seek.
        if (!leaf) return this.activePageScrollScrollerId;
        const id = Number(leaf.getAttribute('pax_id'));
        if (this.nodesLookup.get(id) === leaf) return id;
    }

    private observeScrollerPositions() {
        this.scrollerMeasurementStates.forEach((state, id) => {
            let leaf = this.nodesLookup.get(id);
            if (leaf == null) {
                this.scrollerMeasurementStates.delete(id);
                return;
            }
            // Resumable startup can yield after Create but before the first Update.
            // The DOM's default zero is not yet an observation of authored state.
            if (state.awaitingInitialConfiguration) return;
            if (!state.active && state.stableFrames >= 2 && !isIOSWebKitBrowser()) {
                return;
            }

            let measurement = this.measureScrollerPosition(leaf, state);
            this.recordNativeScroll(state, measurement);
            if (measurement.scrollX !== state.lastMeasuredScrollX
                || measurement.scrollY !== state.lastMeasuredScrollY
                || measurement.presentationScrollX !== state.lastMeasuredPresentationScrollX
                || measurement.presentationScrollY !== state.lastMeasuredPresentationScrollY) {
                this.invalidateSurfaceHostObservation();
            }
            const dx = measurement.presentationScrollX - state.lastMeasuredPresentationScrollX;
            const dy = measurement.presentationScrollY - state.lastMeasuredPresentationScrollY;
            const moved =
                Math.abs(measurement.scrollX - state.lastMeasuredScrollX) > 0.1
                || Math.abs(measurement.scrollY - state.lastMeasuredScrollY) > 0.1
                || Math.abs(dx) > 0.1 || Math.abs(dy) > 0.1;

            if (state.delegatesToPageScroll && Math.abs(dy) > 0.1) {
                this.presentation?.observePageScroll(id, state.lastMeasuredPresentationScrollY,
                    measurement.presentationScrollY, state.viewportHeight);
            } else if (moved) {
                this.presentation?.observeScrollMotion();
            }
            if (moved) this.onScrollMotion?.(id, dx, dy, state.delegatesToPageScroll);
            if (moved) this.surfaceTrace?.observeScroll(id, measurement.presentationScrollX, measurement.presentationScrollY,
                [state.lastMeasuredPresentationScrollX, state.lastMeasuredPresentationScrollY]);
            if (moved && (this.onAdmissionScroll || this.onPageMotion)) {
                const viewport = this.layoutViewport;
                const page = state.delegatesToPageScroll || !!(state.isRootScroller && viewport && state.clipContent &&
                    state.viewportWidth !== undefined && state.viewportHeight !== undefined &&
                    nearlyEqual(state.viewportWidth, viewport.width) && nearlyEqual(state.viewportHeight, viewport.height) &&
                    isViewportAnchoredTransform(state.transform));
                if (page) {
                    this.onAdmissionScroll?.(id, true);
                    this.onPageMotion?.();
                } else if (this.onAdmissionScroll) {
                    state.admissionScrollPending = true;
                }
            }

            state.lastMeasuredScrollX = measurement.scrollX;
            state.lastMeasuredScrollY = measurement.scrollY;
            state.lastMeasuredPresentationScrollX = measurement.presentationScrollX;
            state.lastMeasuredPresentationScrollY = measurement.presentationScrollY;

            state.stableFrames = moved ? 0 : state.stableFrames + 1;
            if (state.stableFrames >= 2) {
                state.active = false;
            }
        });
    }

    wheelRegionsUpdate(patch: WheelRegionsPatch) {
        this.wheelRegions ??= new WheelRegions();
        this.wheelRegions.update(patch, id => this.nodesLookup.get(id), (element, parent) => {
            this.layers.addElement(element, parent, 0);
        });
    }

    private applyLeafPlacement(
        leaf: HTMLElement,
        patch: { parentFrame?: number | null; zIndex?: number | null },
    ) {
        if (patch.parentFrame !== undefined) {
            if (this.layers.addElement(leaf, patch.parentFrame ?? undefined, 0)) {
                this.surfacePlanPending = true;
            }
        }
        if (patch.zIndex != null) {
            leaf.style.zIndex = patch.zIndex.toString();
        }
    }

    private applyContainerPlacement(
        id: number,
        patch: { parentFrame?: number | null },
    ) {
        if (patch.parentFrame !== undefined) {
            this.layers.updateContainerParent(id, patch.parentFrame ?? undefined);
        }
    }

    private forgetNativeElement(id: number) {
        this.pendingFocus?.delete(id);
        const element = this.nodesLookup.get(id);
        if (element) this.layers.removeElementMask(element, id);
        this.nodesLookup.delete(id);
    }

    nativeMaskUpdate(patch: NativeMaskUpdatePatch) {
        let node: HTMLElement = this.nodesLookup.get(patch.id!)!;
        if (!node) {
            return;
        }
        this.layers.updateElementMask(node, patch.id!, patch.entries, patch.sizeX, patch.sizeY);
    }

    checkboxCreate(patch: AnyCreatePatch) {
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);
        
        const checkbox = this.objectManager.getFromPool(INPUT) as HTMLInputElement;
        checkbox.type = "checkbox";
        checkbox.style.margin = "0";
        checkbox.setAttribute("class", CHECKBOX_CLASS);
        checkbox.addEventListener("change", (event) => {
            //Reset the checkbox state (state changes only allowed through engine)
            const is_checked = (event.target as HTMLInputElement).checked;
            checkbox.checked = !is_checked;
            
            let message = {
                "FormCheckboxToggle": {
                    "id": patch.id,
                    "state": is_checked,
                }
            }
            this.chassis!.interrupt(message, undefined);
        });

        let checkbox_div: HTMLDivElement = this.objectManager.getFromPool(DIV);
        checkbox_div.appendChild(checkbox);
        checkbox_div.setAttribute("class", NATIVE_LEAF_CLASS)
        checkbox_div.setAttribute("pax_id", String(patch.id));
        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(checkbox_div, patch.parentFrame, patch.renderLayerId);
        }
        this.nodesLookup.set(patch.id!, checkbox_div);
    }

    
    checkboxUpdate(patch: CheckboxUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!);
        let checkbox = leaf!.firstChild as HTMLInputElement;
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);

        if (patch.checked !== null) {
            checkbox.checked = patch.checked!;
        }

        if (patch.background != null) {
            checkbox.style.background = toCssColor(patch.background);
        }

        if (patch.borderRadius != null) {
            checkbox.style.borderRadius = patch.borderRadius + "px";
        }

        if (patch.outlineWidth !== undefined) {
            checkbox.style.borderWidth = patch.outlineWidth + "px";
        }

        if (patch.outlineColor != null) {
            checkbox.style.borderColor = toCssColor(patch.outlineColor);
        }

        if (patch.backgroundChecked != null) {
            checkbox.style.setProperty("--checked-color", toCssColor(patch.backgroundChecked));
        }
    }

    checkboxDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    nativeImageCreate(patch: AnyCreatePatch) {
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);
        
        const nativeImage = this.objectManager.getFromPool(IMAGE) as HTMLImageElement;
        nativeImage.style.margin = "0";

        let nativeImage_div: HTMLDivElement = this.objectManager.getFromPool(DIV);
        nativeImage_div.appendChild(nativeImage);
        nativeImage_div.setAttribute("class", NATIVE_LEAF_CLASS)
        nativeImage_div.setAttribute("pax_id", String(patch.id));
        // Occlusion masks hide pixels without removing browser hit regions. Images
        // need no native input: Pax raycasts their events, while wheels must reach
        // the visible scroller rather than a masked image's ancestor scroller.
        nativeImage_div.style.pointerEvents = "none";
        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(nativeImage_div, patch.parentFrame, patch.renderLayerId);
        }
        this.nodesLookup.set(patch.id!, nativeImage_div);
    }

    
    nativeImageUpdate(patch: NativeImageUpdatePatch) {
        const leaf = this.nodesLookup.get(patch.id!)!;
        const nativeImage = leaf.firstChild as HTMLImageElement;
        this.applyLeafPlacement(leaf, patch);
        updateCommonProps(leaf, patch);
        if (patch.transform) this.layers.updateMediaMaskTransform(leaf, patch.transform);
        if (patch.url != null) {
            nativeImage.setAttribute("src", patch.url);
        }
        if (patch.fit != null) {
            nativeImage.style.objectFit = patch.fit;
        }
    }

    nativeImageDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    compositorSurfaceCreate({id, parentFrame, renderLayerId}: AnyCreatePatch) {
        if (id == null || renderLayerId == null) throw new Error("Missing compositor surface id or render layer");
        const leaf: HTMLDivElement = this.objectManager.getFromPool(DIV);
        leaf.setAttribute("class", NATIVE_LEAF_CLASS);
        leaf.setAttribute("pax_id", String(id));
        this.compositorSurfaces.set(id, new CompositorSurface(leaf));
        this.layers.addElement(leaf, parentFrame, renderLayerId);
        this.nodesLookup.set(id, leaf);
    }

    compositorSurfaceUpdate(patch: CompositorSurfacePatch) {
        const surface = this.compositorSurfaces.get(patch.id)!;
        const {leaf} = surface;
        this.applyLeafPlacement(leaf, {parentFrame: patch.parent_frame, zIndex: patch.z_index});
        updateCommonProps(leaf, patch, leaf);
        surface.update(patch);
    }

    compositorSurfaceDelete(id: number) {
        const surface = this.compositorSurfaces.get(id);
        if (!surface) return;
        surface.leaf.remove();
        this.compositorSurfaces.delete(id);
        this.forgetNativeElement(id);
    }

    nativeVideoCreate(patch: AnyCreatePatch) {
        const {id, parentFrame, renderLayerId} = patch;
        if (id == null || renderLayerId == null) throw new Error("Missing NativeVideo id or render layer");
        const leaf: HTMLDivElement = this.objectManager.getFromPool(DIV);
        leaf.setAttribute("class", NATIVE_LEAF_CLASS);
        leaf.setAttribute("pax_id", String(id));
        this.nativeVideos.set(id, new NativeVideo(leaf));
        this.layers.addElement(leaf, parentFrame, renderLayerId);
        this.nodesLookup.set(id, leaf);
    }

    nativeVideoUpdate(patch: NativeVideoPatch) {
        const video = this.nativeVideos.get(patch.id)!;
        if (patch.parent_frame !== undefined || patch.z_index != null) {
            this.applyLeafPlacement(video.leaf, {parentFrame: patch.parent_frame, zIndex: patch.z_index});
        }
        updateCommonProps(video.leaf, patch);
        if (patch.transform) this.layers.updateMediaMaskTransform(video.leaf, patch.transform);
        video.update(patch);
    }

    nativeVideoDelete(id: number) {
        const video = this.nativeVideos.get(id);
        if (!video) return;
        video.dispose();
        video.leaf.remove();
        this.nativeVideos.delete(id);
        this.forgetNativeElement(id);
    }

    youtubeVideoCreate(patch: AnyCreatePatch) {
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);

        const youtubeVideo = this.objectManager.getFromPool(YOUTUBE_VIDEO) as HTMLIFrameElement;
        youtubeVideo.width = "560";
        youtubeVideo.height = "315";
        youtubeVideo.title = "YouTube video player";
        youtubeVideo.frameBorder = "0";
        youtubeVideo.allow = "accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share";
        youtubeVideo.referrerPolicy = "strict-origin-when-cross-origin";
        youtubeVideo.allowFullscreen = true;

        let youtubeVideo_div: HTMLDivElement = this.objectManager.getFromPool(DIV);
        youtubeVideo_div.appendChild(youtubeVideo as Node);
        //The above fails: 'appendChild' on 'Node': parameter 1 is not of type 'Node'

        youtubeVideo_div.setAttribute("class", NATIVE_LEAF_CLASS)
        youtubeVideo_div.setAttribute("pax_id", String(patch.id));
        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(youtubeVideo_div, patch.parentFrame, patch.renderLayerId);
        }
        this.nodesLookup.set(patch.id!, youtubeVideo_div);
    }

    youtubeVideoUpdate(patch: YoutubeVideoUpdatePatch) {
        //retrieve the iframe; update its width, height, and src
        let leaf = this.nodesLookup.get(patch.id!);
        let youtubeVideo = leaf!.firstChild as HTMLIFrameElement;
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);
        if (patch.url != null) {
            youtubeVideo.src = patch.url;
        }
        if (patch.size_x != null) {
            youtubeVideo.width = patch.size_x.toString();
        }
        if (patch.size_y != null) {
            youtubeVideo.height = patch.size_y.toString();
        }
    }

    youtubeVideoDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    createTextboxElement(isTextArea: boolean): HTMLInputElement | HTMLTextAreaElement {
        const textbox = isTextArea
            ? document.createElement("textarea") as HTMLTextAreaElement
            : this.objectManager.getFromPool(INPUT) as HTMLInputElement;

        if (!isTextArea) {
            (textbox as HTMLInputElement).type = "text";
        } else {
            (textbox as HTMLTextAreaElement).rows = 2;
            textbox.style.resize = "none";
        }
        textbox.style.margin = "0";
        textbox.style.padding = "0";
        textbox.style.paddingInline = "5px 5px";
        textbox.style.paddingBlock = "0";
        textbox.style.borderWidth = "0";
        textbox.style.boxSizing = "border-box";
        return textbox;
    }

    attachTextboxListeners(textbox: TextboxElement, id: number, revision = 0) {
        const edit: TextboxEdit = {revision, composing: false, listeners: new AbortController()};
        const {signal} = edit.listeners;
        textboxEdits.set(textbox, edit);
        textbox.addEventListener("compositionstart", () => { edit.composing = true; }, {signal});
        textbox.addEventListener("compositionend", () => {
            edit.composing = false;
            // The final input event can follow compositionend. A newer edit
            // or model patch supersedes any correction held during preedit.
            setTimeout(() => {
                if (!signal.aborted && !edit.composing && edit.deferred !== undefined) {
                    applyTextboxValue(textbox, edit.deferred);
                    edit.deferred = undefined;
                }
            }, 0);
        }, {signal});
        textbox.addEventListener("keydown", (event) => {
            // keyCode 229 covers engines that clear isComposing before the
            // confirmation keydown. Multiline Return remains native editing.
            const key = event as KeyboardEvent;
            if (textbox instanceof HTMLTextAreaElement || key.key !== "Enter" ||
                key.isComposing || edit.composing || key.keyCode === 229) return;
            // Pax owns this action; an embedding HTML form must not also submit.
            key.preventDefault();
            if (key.repeat) return;
            this.chassis!.interrupt({FormTextboxSubmit: {id, text: textbox.value}}, undefined);
        }, {signal});
        textbox.addEventListener("input", (_event) => {
            edit.deferred = undefined;
            edit.revision = (edit.revision + 1) >>> 0;
            let message = {
                "FormTextboxInput": {
                    "edit_revision": edit.revision,
                    "id": id,
                    "text": textbox.value,
                }
            }
            this.chassis!.interrupt(message, undefined);
        }, {signal});

        textbox.addEventListener("change", (_event) => {
            let message = {
                "FormTextboxChange": {
                    "id": id,
                    "text": textbox.value,
                }
            }
            this.chassis!.interrupt(message, undefined);
        }, {signal});
    }

    textboxCreate(patch: AnyCreatePatch) {
        const textbox = this.createTextboxElement(false);
        this.attachTextboxListeners(textbox, patch.id!);

        let textboxDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        textboxDiv.appendChild(textbox);
        textboxDiv.setAttribute("class", NATIVE_LEAF_CLASS)
        textboxDiv.setAttribute("pax_id", String(patch.id));

        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(textboxDiv, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, textboxDiv);
        } else {
            throw new Error("undefined id or renderLayer");
        }

    }

    
    textboxUpdate(patch: TextboxUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!);
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);
        let textbox = leaf!.firstChild as HTMLInputElement | HTMLTextAreaElement;

        if (patch.is_text_area != null) {
            const shouldUseTextarea = patch.is_text_area;
            const isTextarea = textbox instanceof HTMLTextAreaElement;
            if (shouldUseTextarea !== isTextarea) {
                const replacement = this.createTextboxElement(shouldUseTextarea);
                replacement.value = textbox.value;
                replacement.placeholder = textbox.placeholder;
                const edit = textboxEdits.get(textbox)!;
                edit.listeners.abort();
                this.attachTextboxListeners(replacement, patch.id!, edit.revision);
                leaf!.replaceChild(replacement, textbox);
                textbox = replacement;
            }
        }

        // set to 10px less to give space for left-padding
        if (patch.size_x != null) {
            (leaf!.firstChild! as HTMLElement).style.width = (patch.size_x - 10) + "px";
        }
        if (patch.size_y != null) {
            (leaf!.firstChild! as HTMLElement).style.height = patch.size_y + "px";
        }

        applyTextStyle(textbox, textbox, patch.style);

        if (patch.background != null) {
            textbox.style.background = toCssColor(patch.background);
        }

        if (patch.outline_width != null) {
            if (patch.outline_width < 0.1) {
                textbox.style.outline = "none";
            } else {
                textbox.style.outlineWidth = patch.outline_width + "px";
                if (patch.outline_color != null) {
                    textbox.style.outlineColor = toCssColor(patch.outline_color);
                }
            }
        }

        if (patch.stroke_width != null) {
            if (patch.stroke_width < 0.1) {
                textbox.style.border = "none";
            } else {
                //We may support styles other than solid in the future; this is a better default than the browser's for now
                textbox.style.borderStyle = "solid";
                textbox.style.borderWidth = patch.stroke_width + "px";
                if (patch.stroke_color != null) {
                    textbox.style.borderColor = toCssColor(patch.stroke_color);
                }
                if (patch.corner_radius != null) {
                    textbox.style.borderRadius = patch.corner_radius + "px";
                }
            }
        }

        if (patch.placeholder != null) {
            textbox.placeholder = patch.placeholder;
        }

        if (patch.text != null) {
            this.reconcileTextboxValue(textbox, patch.text, patch.editRevision ?? 0);
        }

        if (patch.focus_on_mount) {
            // A multiline change can replace the control while it is parked.
            this.queueFocus(patch.id!, () => (leaf!.firstChild as TextboxElement).focus(), 10);
        } else if (patch.focus_on_mount === false) {
            this.pendingFocus?.delete(patch.id!);
        }
    }

    private queueFocus(id: number, focus: () => void, delay: number) {
        (this.pendingFocus ??= new Map()).set(id, focus);
        if (!delay) return this.admitFocus(id);
        setTimeout(() => {
            if (this.pendingFocus?.get(id) === focus) this.admitFocus(id);
        }, delay);
    }

    admitFocus(id: number) {
        const focus = this.pendingFocus?.get(id);
        if (!focus) return;
        const leaf = this.nodesLookup.get(id);
        if (!leaf?.isConnected || leaf.inert || leaf.hasAttribute('data-pax-group-parked')) return;
        this.pendingFocus!.delete(id);
        focus();
    }

    reconcileTextboxValue(textbox: TextboxElement, text: string, revision: number) {
        const edit = textboxEdits.get(textbox)!;
        // A GPU presentation fence can deliver this patch after more keystrokes.
        if (revision !== edit.revision) return;
        if (edit.composing) {
            edit.deferred = text === textbox.value ? undefined : text;
        } else {
            edit.deferred = undefined;
            applyTextboxValue(textbox, text);
        }
    }

    textboxDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            // Removing the focused field can synchronously fire change after
            // the engine has already retired its owner.
            textboxEdits.get(oldNode.firstChild as TextboxElement)?.listeners.abort();
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }


    
    radioListCreate(patch: AnyCreatePatch) {
        let fields = document.createElement('fieldset') as HTMLFieldSetElement;
        fields.dataset.paxSelectedId = "0";
        fields.style.border = "0";
        fields.style.margin = "0";
        fields.style.padding = "0";
        fields.style.display = "flex";
        fields.style.flexDirection = "column";
        fields.style.justifyContent = "center";
        fields.style.width = "100%";
        fields.style.height = "100%";
        fields.style.boxSizing = "border-box";
        fields.addEventListener('change', (event) => {
            let target = event.target as HTMLElement | undefined;
            if (target && target.matches("input[type='radio']")) {
                // get the index of the triggered radio button in the fieldset
                let container = target.parentNode as Element;
                let index = Array.from(container!.parentNode!.children).indexOf(container);
                if (index < 0) return;
                fields.dataset.paxSelectedId = index.toString();
                let message = {
                    "FormRadioListChange": {
                        "id": patch.id!,
                        "selected_id": index,
                    }
                }
                this.chassis!.interrupt(message, undefined);
            }
        });

        let radioListDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        radioListDiv.setAttribute("class", NATIVE_LEAF_CLASS)
        radioListDiv.setAttribute("pax_id", String(patch.id));
        radioListDiv.appendChild(fields);

        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(radioListDiv, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, radioListDiv);
        } else {
            throw new Error("undefined id or renderLayer");
        }

    }

    
    radioListUpdate(patch: RadioListUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!);
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);
        if (patch.style != null) {
            applyTextStyle(leaf!, leaf!, patch.style);
        }

        let fields = leaf!.firstChild as HTMLFieldSetElement;
        if (patch.selected_id != null) {
            fields.dataset.paxSelectedId = patch.selected_id.toString();
        }
        if (patch.options != null) {
            fields!.innerHTML = "";
            patch.options.forEach((optionText, index) => {
                let row = document.createElement('label') as HTMLLabelElement;
                row.style.alignItems = "center";
                row.style.display = "flex";
                row.style.flex = "1 1 auto";
                row.style.width = "100%";
                row.style.boxSizing = "border-box";
                row.style.paddingRight = "12px";
                row.style.cursor = "pointer";
                row.style.userSelect = "none";
                const option = document.createElement('input') as HTMLInputElement;
                option.type = "radio";
                option.name = `radio-${patch.id}`;
                option.value = optionText.toString();
                option.id = `radio-${patch.id}-${index}`;
                option.setAttribute("class", RADIO_LIST_CLASS);
                row.appendChild(option);
                const labelText = document.createElement('span') as HTMLSpanElement;
                labelText.textContent = optionText.toString();
                labelText.style.flex = "1 1 auto";
                row.appendChild(labelText);
                fields.appendChild(row);
            });
        }

        if (patch.options != null || patch.selected_id != null) {
            const selected = Number(fields.dataset.paxSelectedId);
            for (let index = 0; index < fields.children.length; index++) {
                const radio = fields.children[index]
                    .querySelector("input[type='radio']") as HTMLInputElement | null;
                if (radio && radio.checked !== (index === selected)) {
                    radio.checked = index === selected;
                }
            }
        }

        if (patch.background != null) {
           fields.style.setProperty("--background-color", toCssColor(patch.background));
        }

        if (patch.backgroundChecked != null) {
           fields.style.setProperty("--selected-color", toCssColor(patch.backgroundChecked));
        }

        if (patch.outlineWidth != null) {
            fields.style.setProperty("--border-width", patch.outlineWidth + "px");
        }

        if (patch.outlineColor != null) {
            fields.style.setProperty("--border-color",  toCssColor(patch.outlineColor));
        }
    }

    radioListDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    
    sliderCreate(patch: AnyCreatePatch) {
        const slider = this.objectManager.getFromPool(INPUT) as HTMLInputElement;
        slider.type = "range";
        slider.style.padding = "0px";
        slider.style.margin = "0px";
        slider.style.appearance = "none";
        slider.style.display = "block";
        slider.addEventListener("input", (_event) => {
            let message = {
                "FormSliderChange": {
                    "id": patch.id!,
                    "value": parseFloat(slider.value),
                }
            }
            this.chassis!.interrupt(message, undefined);
        });

        let sliderDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        sliderDiv.appendChild(slider);
        sliderDiv.setAttribute("class", NATIVE_LEAF_CLASS)
        sliderDiv.style.overflow = "visible";
        sliderDiv.style.contain = "layout style";
        sliderDiv.setAttribute("pax_id", String(patch.id));

        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(sliderDiv, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, sliderDiv);
        } else {
            throw new Error("undefined id or renderLayer");
        }

    }

    
    sliderUpdate(patch: SliderUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!);
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);
        let slider = leaf!.firstChild as HTMLInputElement;

        if (patch.step != null && patch.step.toString() != slider.step) {
            slider.step = patch.step.toString();
        }
        if (patch.min != null && patch.min.toString() != slider.min) {
            slider.min = patch.min.toString();
        }
        if (patch.max != null && patch.max.toString() != slider.max) {
            slider.max = patch.max.toString();
        }
        if (patch.value != null && patch.value.toString() != slider.value) {
            slider.value = patch.value.toString();
        }

        if (patch.accent != null) {
            let color =  toCssColor(patch.accent);   
            slider.style.accentColor = color;
        }

        if (patch.background != null) {
            let color =  toCssColor(patch.background);   
            slider.style.backgroundColor = color;
        }

        if (patch.borderRadius != null) {
            slider.style.borderRadius = patch.borderRadius + "px";
        }
    }

    sliderDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    dropdownCreate(patch: AnyCreatePatch) {
        const dropdown = this.objectManager.getFromPool(SELECT) as HTMLSelectElement;
        dropdown.dataset.paxSelectedId = "0";
        dropdown.addEventListener("change", (event) => {
            const selected = (event.target as HTMLSelectElement).selectedIndex;
            if (selected < 0) return;
            dropdown.dataset.paxSelectedId = selected.toString();
            let message = {
                "FormDropdownChange": {
                    "id": patch.id!,
                    "selected_id": selected,
                }
            }
            this.chassis!.interrupt(message, undefined);
        });


        let textboxDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        textboxDiv.appendChild(dropdown);
        textboxDiv.setAttribute("class", NATIVE_LEAF_CLASS)
        textboxDiv.setAttribute("pax_id", String(patch.id));

        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(textboxDiv, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, textboxDiv);
        } else {
            throw new Error("undefined id or renderLayer");
        }

    }

    
    dropdownUpdate(patch: DropdownUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!);
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);
        let dropdown = leaf!.firstChild as HTMLSelectElement;
        applyTextStyle(dropdown, dropdown, patch.style);
        dropdown.style.borderStyle = "solid";

        if (patch.background != null) {
            dropdown.style.backgroundColor = toCssColor(patch.background);
        }
        if (patch.stroke_color != null) {
            dropdown.style.borderColor = toCssColor(patch.stroke_color);
        }
        if (patch.stroke_width != null) {
            dropdown.style.borderWidth = patch.stroke_width + "px";
        }

        if (patch.borderRadius != null) {
            dropdown.style.borderRadius = patch.borderRadius + "px";
        }

        // The engine sends delta patches. Replacing options can reset the DOM
        // selection even when selected_id itself did not change.
        if (patch.selected_id != null) {
            dropdown.dataset.paxSelectedId = patch.selected_id.toString();
        }
        if (patch.options != null) {
            // Iterate over the options array and create option elements

            //clear children
            dropdown.innerHTML = "";

            patch.options.forEach((optionText, index) => {
                const option = document.createElement('option') as HTMLOptionElement;
                option.value = index.toString();
                option.textContent = optionText;
                dropdown.appendChild(option);
            });
        }

        const requested = Number(dropdown.dataset.paxSelectedId);
        const selected = requested < dropdown.options.length ? requested : -1;
        if (dropdown.selectedIndex !== selected) {
            dropdown.selectedIndex = selected;
        }
    }

    dropdownDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    buttonCreate(patch: AnyCreatePatch) {
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);
        
        const button = this.objectManager.getFromPool(BUTTON) as HTMLButtonElement;
        // Submission is routed by Pax, independently of any embedding HTML form.
        button.type = "button";
        const textContainer = this.objectManager.getFromPool(DIV) as HTMLDivElement;
        const textChild = this.objectManager.getFromPool(DIV) as HTMLDivElement;
        button.setAttribute("class", BUTTON_CLASS);
        textContainer.setAttribute("class", BUTTON_TEXT_CONTAINER_CLASS);
        textChild.style.margin = "0";
        button.addEventListener("click", (_event) => {
            let message = {
                "FormButtonClick": {
                    "id": patch.id!,
                }
            }
            this.chassis!.interrupt(message, undefined);
        });

        let buttonDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        textContainer.appendChild(textChild);
        button.appendChild(textContainer);
        buttonDiv.appendChild(button);
        buttonDiv.setAttribute("class", NATIVE_LEAF_CLASS)
        buttonDiv.setAttribute("pax_id", String(patch.id));
        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(buttonDiv, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, buttonDiv);
        } else {
            throw new Error("undefined id or renderLayer");
        }
    }

    
    buttonUpdate(patch: ButtonUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!);
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);
        console.assert(leaf !== undefined);
        let button = leaf!.firstChild as HTMLElement;
        let textContainer = button!.firstChild as HTMLElement;
        let textChild = textContainer.firstChild as HTMLElement;


        // Apply the content
        if (patch.content != null) {
            textChild.innerHTML = snarkdown(patch.content);
        }
        // if not applied, rendering moves button down
        if (textChild.innerHTML.length == 0) {
            textChild.innerHTML = " ";
        }

        if (patch.color != null) {
            button.style.background = toCssColor(patch.color);
        }

        if (patch.hoverColor != null) {
            let color = toCssColor(patch.hoverColor);
            button.style.setProperty("--hover-color", color);
        }

        if (patch.borderRadius != null) {
            button.style.borderRadius = patch.borderRadius + "px";
        }

        if (patch.outlineStrokeColor != null) {
            button.style.borderColor = toCssColor(patch.outlineStrokeColor);
        }

        if (patch.outlineStrokeWidth != null) {
            button.style.borderWidth = patch.outlineStrokeWidth + "px";
        }
        
        applyTextStyle(textContainer, textChild, patch.style);
    }

    buttonDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    photoPickerCreate(patch: AnyCreatePatch) {
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);

        const input = this.objectManager.getFromPool(INPUT) as HTMLInputElement;
        input.type = "file";
        input.accept = "image/*";
        input.multiple = true;
        input.dataset.source = "library";
        input.dataset.requestId = "0";
        input.dataset.lastTrigger = "0";
        input.dataset.includeBytes = "true";
        input.dataset.maxBytesPerPhoto = String(25 * 1024 * 1024);
        input.style.position = "absolute";
        input.style.inset = "0";
        input.style.width = "100%";
        input.style.height = "100%";
        input.style.opacity = "0";
        input.style.cursor = "pointer";
        input.style.pointerEvents = "auto";
        input.addEventListener("change", () => {
            const files = input.files;
            queueMicrotask(async () => {
                await this.dispatchPhotoPickerSelection(patch.id!, input, files);
                input.value = "";
            });
        });

        let leaf: HTMLDivElement = this.objectManager.getFromPool(DIV);
        leaf.appendChild(input);
        leaf.setAttribute("class", NATIVE_LEAF_CLASS);
        leaf.setAttribute("pax_id", String(patch.id));
        leaf.style.pointerEvents = "auto";
        leaf.style.overflow = "hidden";

        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(leaf, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, leaf);
        } else {
            throw new Error("undefined id or renderLayer");
        }
    }

    photoPickerUpdate(patch: PhotoPickerUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!);
        console.assert(leaf !== undefined);
        this.applyLeafPlacement(leaf!, patch);
        updateCommonProps(leaf!, patch);

        const input = leaf!.firstChild as HTMLInputElement;
        if (patch.accept != null) {
            input.accept = patch.accept;
        }
        if (patch.allowMultiple != null) {
            input.multiple = patch.allowMultiple;
        }
        if (patch.source != null) {
            input.dataset.source = patch.source;
            if (patch.source === "camera") {
                input.setAttribute("capture", "environment");
            } else {
                input.removeAttribute("capture");
            }
        }
        if (patch.includeBytes != null) {
            input.dataset.includeBytes = String(patch.includeBytes);
        }
        if (patch.maxBytesPerPhoto != null) {
            input.dataset.maxBytesPerPhoto = String(patch.maxBytesPerPhoto);
        }
        if (patch.trigger != null) {
            const nextTrigger = String(patch.trigger);
            const previousTrigger = input.dataset.lastTrigger;
            input.dataset.requestId = nextTrigger;
            input.dataset.lastTrigger = nextTrigger;
            if (previousTrigger != null && previousTrigger !== nextTrigger && patch.trigger > 0) {
                input.click();
            }
        }
    }

    photoPickerDelete(id: number) {
        let oldNode = this.nodesLookup.get(id);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    private async dispatchPhotoPickerSelection(id: number, input: HTMLInputElement, files: FileList | null) {
        const fileList = Array.from(files ?? []);
        if (fileList.length === 0) {
            this.dispatchPhotoPickerResult(id, input, "cancelled", null, [], []);
            return;
        }

        const includeBytes = input.dataset.includeBytes !== "false";
        const maxBytes = Number(input.dataset.maxBytesPerPhoto ?? 0);
        const photos: any[] = [];
        const payloads: Uint8Array[] = [];
        const rejected: string[] = [];
        const failures: string[] = [];

        for (let index = 0; index < fileList.length; index++) {
            const file = fileList[index]!;
            if (maxBytes > 0 && file.size > maxBytes) {
                rejected.push(file.name || `photo ${index + 1}`);
                continue;
            }

            try {
                const handle = URL.createObjectURL(file);
                const dimensions = await this.readPhotoDimensions(file, handle);
                const bytes = includeBytes ? new Uint8Array(await file.arrayBuffer()) : new Uint8Array();
                payloads.push(bytes);
                photos.push({
                    temp_id: `${id}-${input.dataset.requestId ?? "0"}-${index}-${file.lastModified}-${file.size}`,
                    file_name: file.name || null,
                    mime_type: file.type || "image/*",
                    byte_size: file.size,
                    width: dimensions.width,
                    height: dimensions.height,
                    source_kind: input.dataset.source === "camera" ? "camera" : "file",
                    handle,
                });
            } catch (err) {
                failures.push(err instanceof Error ? err.message : String(err));
            }
        }

        const hasRejected = rejected.length > 0;
        const status = hasRejected && photos.length === 0
            ? "size_limit_exceeded"
            : (photos.length === 0 && failures.length > 0 ? "failed" : "selected");
        const message = hasRejected
            ? `Skipped ${rejected.length} photo(s) over the configured byte limit.`
            : (failures[0] ?? null);
        this.dispatchPhotoPickerResult(id, input, status, message, photos, payloads);
    }

    private dispatchPhotoPickerResult(
        id: number,
        input: HTMLInputElement,
        status: string,
        message: string | null,
        photos: any[],
        payloads: Uint8Array[],
    ) {
        this.chassis!.interrupt({
            "PhotoPicker": {
                "id": id,
                "request_id": Number(input.dataset.requestId ?? 0),
                "status": status,
                "message": message,
                "photos": photos,
            }
        }, payloads);
        this.postAsyncInterruptFlush?.();
    }

    private async readPhotoDimensions(file: File, handle: string): Promise<{ width?: number, height?: number }> {
        try {
            if ("createImageBitmap" in window) {
                const bitmap = await createImageBitmap(file);
                const dimensions = { width: bitmap.width, height: bitmap.height };
                bitmap.close();
                return dimensions;
            }
        } catch (_err) {}

        return new Promise(resolve => {
            const image = new Image();
            image.onload = () => resolve({ width: image.naturalWidth, height: image.naturalHeight });
            image.onerror = () => resolve({});
            image.src = handle;
        });
    }

    presentationDemand() {
        return this.surfaceCoordinator?.presentationDemand();
    }

    presentationCoverage() {
        return this.surfaceCoordinator?.presentationCoverage();
    }

    requiredPageTileOwner(canvas: HTMLCanvasElement) {
        const id = this.activePageScrollScrollerId;
        if (id == null || this.surfacePlanPending || this.pendingScrollerUpdates.has(id)) return;
        const state = this.scrollerMeasurementStates.get(id);
        if (state?.delegatesToPageScroll && !state.awaitingInitialConfiguration
            && state.contentLayerId === Number(canvas.dataset.layerId)
            && canvas.dataset.hostSignature === 'scroller:' + id
            && this.scrollerHosts.get(id)?.canvasHost === canvas.parentElement
            && this.surfaceCoordinator?.isRequiredTile(canvas)) return id;
    }

    admissionIds() { return this.nodesLookup.keys(); }
    admissionNode(id: number) { return this.nodesLookup.get(id); }

    firstContentState(id: number) {
        const text = this.textStates.get(id);
        if (text) return text.startupReady && text.presented ? 'ready' : 'text';
        const image = this.nodesLookup.get(id)?.firstElementChild;
        if (image instanceof HTMLImageElement) return image.complete ? 'ready' : 'image';
        return 'missing';
    }

    startupSurfacesReady(reason?: unknown): boolean {
        return this.surfaceCoordinator?.presentationReady(reason) ?? false;
    }

    startupTextReady(): boolean {
        // Previewed text may be visible already, but its latest measurement
        // must still settle before startup releases queued input.
        for (const state of this.textStates.values()) {
            if (!state.startupReady) return false;
        }
        return true;
    }

    private recordMeasuredTextLayout(revision: number) {
        if (!this.coherentInitialText || !this.pendingTextPresentation.size) return;
        // The entire observer delivery has reached the engine. A still-unmeasured
        // intrinsic row can move its siblings, even when their own metrics exist.
        for (const [id, state] of this.textStates) {
            if (state.startupReady) continue;
            const node = this.nodesLookup.get(id)!;
            if (node.style.width === 'auto' || node.style.height === 'auto') return;
        }
        for (const state of this.pendingTextPresentation.values()) {
            state.recordMeasuredLayout(revision, this.textLayoutValidFrom);
        }
    }

    publishInitialText(revision: number | undefined) {
        if (revision === undefined || !this.pendingTextPresentation.size) return;
        const allCurrent = revision === this.textFeedbackRevision && this.startupTextReady();
        for (const [id, state] of this.pendingTextPresentation) {
            const node = this.nodesLookup.get(id)!;
            if (state.onPresent || node.hasAttribute('data-pax-group-parked')) continue;
            let settled = allCurrent;
            if (node.style.width === 'auto' || node.style.height === 'auto') {
                if (!state.measuredThrough(revision)) continue;
                // New text created by this publication cannot retroactively
                // invalidate a measured pose. Later feedback owns a later scene.
                settled ||= state.measuredLayoutIn(this.textLayoutValidFrom, revision);
            } else if (!allCurrent || !node.style.transform || !hasFixedTextBoxAndContent(node)) {
                // A fixed box can still follow an intrinsic row. Leave it on the
                // ordinary path until a published pose consumes current feedback.
                continue;
            }
            if (state.afterFrame(settled)) {
                node.style.visibility = "";
                this.pendingTextPresentation.delete(id);
            }
        }
    }

    finishTextFrame(phase: 'all' | 'parked' | 'remaining' | 'startup-settled' = 'all'): Set<number> | undefined {
        let released: Set<number> | undefined;
        for (const [id, state] of this.pendingTextPresentation) {
            const node = this.nodesLookup.get(id)!;
            if (phase === 'parked' || phase === 'remaining') {
                // A published park keeps this leaf hidden and inert. A pending
                // focus callback still needs its ordinary post-draw opportunity.
                const canAdvanceEarly = !state.onPresent && node.hasAttribute('data-pax-group-parked');
                if (canAdvanceEarly !== (phase === 'parked')) continue;
            }
            // The shared renderer owns visible measured text until its geometry
            // reaches a displayed scene. Drawing can finish while that pose is held.
            if (this.coherentInitialText && phase !== 'startup-settled' && !state.onPresent
                && !node.hasAttribute('data-pax-group-parked')
                && (node.style.width === 'auto' || node.style.height === 'auto')) continue;
            // Both dimensions came from Pax. This parked leaf has no browser
            // measurement to feed back through its parent before group admission.
            const fixedParked = phase === 'parked' && state.startupReady && hasFixedTextBoxAndContent(node);
            if (state.afterFrame(phase === 'startup-settled' || fixedParked)) {
                node.style.visibility = "";
                // Focus needs visibility; run it after restoring the leaf's paint.
                state.onPresent?.();
                state.onPresent = undefined;
                this.pendingTextPresentation.delete(id);
                if (phase === 'parked') (released ??= new Set()).add(id);
            }
        }
        return released;
    }

    textCreate(patch: AnyCreatePatch) {
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);

        let textDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        let textChild: HTMLDivElement = this.objectManager.getFromPool(DIV);
        // Text should be allowed to paint outside its measured box by default;
        // otherwise large headings get clipped by native leaf paint containment.
        textDiv.style.visibility = "hidden";
        const state = new InitialTextPresentation();
        this.textStates.set(patch.id!, state);
        this.pendingTextPresentation.set(patch.id!, state);
        textDiv.style.overflow = "visible";
        textDiv.style.contain = "layout style";
        textChild.style.overflow = "visible";
        textChild.setAttribute("contenteditable", "false");
        textChild.innerHTML = "";
        delete textChild.dataset.paxRenderedContentSignature;
        textDiv.addEventListener("click", (_event) => {
            if (textDiv.contentEditable != "false") {
                textChild.focus();
            }
        });
        textChild.addEventListener("input", (_event) => {
            let message = {
              "TextInput": {
                "id": patch.id!,
                "text": textChild.innerText,
              }
            };

            this.chassis!.interrupt(message, undefined);
        });
        textDiv.appendChild(textChild);
        textDiv.setAttribute("class", NATIVE_LEAF_CLASS)
        textDiv.setAttribute("pax_id", String(patch.id));

        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(textDiv, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, textDiv);
        } else {
            throw new Error("undefined id or renderLayer");
        }
    }

    textUpdate(patch: TextUpdatePatch) {
        let leaf = this.nodesLookup.get(patch.id!) as HTMLElement;
        let textChild = leaf!.firstChild as HTMLElement;
        const id = patch.id!;
        const state = this.textStates.get(id)!;
        state.updated = true;
        if (patch.measure_generation != null) {
            if (state.previouslyMeasured) this.textLayoutValidFrom = this.textFeedbackRevision + 1;
            state.requestMeasurement(patch.measure_generation);
        }
        if (patch.style?.font) state.font = patch.style.font.getTextLoader();
        if (patch.style_link?.font) state.linkFont = patch.style_link.font.getTextLoader();
        this.applyLeafPlacement(leaf, patch);
        const syncTextPointerEvents = () => {
            const editable = textChild.getAttribute("contenteditable") !== "false";
            const selectable = textChild.style.userSelect !== "none";
            leaf.style.pointerEvents = editable || selectable ? "auto" : "none";
        };
        const applyClip = (clip: boolean) => {
            const overflow = clip ? "hidden" : "visible";
            leaf.style.overflow = overflow;
            textChild.style.overflow = overflow;
        };
        // should be start listening to this elements size and
        // send interrupts to the engine, or not?
        let start_listening = false;

        // Handle size_x and size_y
        if (patch.size_x != null) {

            // if size_x = -1.0, the engine wants to know
            // this elements size from the chassi.
            if (patch.size_x == -1.0) {
                start_listening = true;
                leaf!.style.width = "auto";
            } else {
                leaf!.style.width = patch.size_x + "px";
            }
        }
        if (patch.size_y != null) {
            if (patch.size_y == -1.0) {
                start_listening = true;
                leaf!.style.height = "auto";
            } else {
                leaf!.style.height = patch.size_y + "px";
            }
        }

        if (start_listening || (patch.measure_generation != null &&
            (leaf.style.width === "auto" || leaf.style.height === "auto"))) {
            this.resizeObserver.unobserve(leaf);
            this.resizeObserver.observe(leaf);
        } else if (leaf.style.width !== "auto" && leaf.style.height !== "auto") {
            state.fixedSize();
            this.resizeObserver.unobserve(leaf);
        }

        // The owner and transform are co-published on coordinate-space changes.
        if (patch.transform_scroller !== undefined) {
            if (patch.transform_scroller == null) delete leaf.dataset.textTransformScroller;
            else leaf.dataset.textTransformScroller = String(patch.transform_scroller);
        }
        if (patch.transform != null) {
            leaf.style.transform = leaf.dataset.textTransformScroller != null
                ? packAffineCoeffsIntoMatrix3DString(patch.transform)
                : nativeWorldTransform(patch.transform);
        }

        if (patch.opacity != null) {
            setLeafLocalOpacity(leaf!, patch.opacity);
        }

        if (patch.editable != null) {
            if (patch.editable == true) {
                textChild.setAttribute("contenteditable", "plaintext-only");
                textChild.style.outline = "none";


                const focus = () => {
                    if (!textChild.isConnected || textChild.getAttribute("contenteditable") === "false") return;
                    textChild.focus();

                    // Move the cursor to the end of the text
                    const range = document.createRange();
                    range.selectNodeContents(textChild);
                    const selection = window.getSelection();
                    selection!.removeAllRanges();
                    selection!.addRange(range)                    
                };
                if (state.presented) this.queueFocus(id, focus, 1);
                else state.onPresent = () => this.queueFocus(id, focus, 0);
                // Focus on the editable div
            } else {
                state.onPresent = undefined;
                this.pendingFocus?.delete(id);
                textChild.setAttribute("contenteditable", "false");
            }
            syncTextPointerEvents();
        }

        if (patch.selectable != null) {
            textChild.style.userSelect = patch.selectable ? "auto" : "none";
            syncTextPointerEvents();
        }

        if (patch.clip != null) {
            applyClip(patch.clip);
        }

        if (patch.wrap != null) textChild.dataset.paxWrap = String(patch.wrap);
        if (patch.markdown != null) textChild.dataset.paxMarkdown = String(patch.markdown);
        if (patch.wrap != null || patch.markdown != null) {
            // Wrapping must not discard authored spaces in plain text. Markdown
            // keeps its renderer's HTML whitespace behavior.
            textChild.style.whiteSpace = textChild.dataset.paxWrap === "false" ? "pre"
                : textChild.dataset.paxMarkdown === "true" ? "normal" : "pre-wrap";
        }

        applyTextStyle(leaf, textChild, patch.style);
        // Content and link style arrive as independent deltas. Inherited CSS
        // values work for existing and future anchors without replacing either.
        if (patch.style_link) applyMarkdownLinkStyle(textChild, patch.style_link);

        // Apply the content
        if (patch.content != null) {
            const renderSignature = `${patch.markdown ? "markdown" : "plain"}:${patch.content}`;
            if (textChild.dataset.paxRenderedContentSignature !== renderSignature) {
                if (patch.markdown) {
                    textChild.innerHTML = renderMarkdownTextContent(patch.content);
                } else {
                    textChild.innerText = patch.content;
                }
                textChild.dataset.paxRenderedContentSignature = renderSignature;
            }
        }

        // Placement-only patches must not traverse content or revisit font gates.
        if (patch.content == null && patch.style == null && patch.style_link == null) return;
        const linkText = Array.from(textChild.querySelectorAll("a"), link => link.textContent ?? "").join("");
        state.waitForTextFonts(textChild.textContent ?? "", linkText, () => {
            if (this.textStates.get(id) !== state) return;
            // ResizeObserver may already have reported the fallback font. Ask for
            // a fresh observation even when the loaded font has identical metrics.
            if (leaf.style.width === "auto" || leaf.style.height === "auto") {
                state.waitForFontMeasurement();
                this.resizeObserver.unobserve(leaf);
                this.resizeObserver.observe(leaf);
            }
            this.requestTextFrame();
        });
        if (!state.fontsReady && state.previouslyMeasured &&
            (leaf.style.width === 'auto' || leaf.style.height === 'auto')) {
            this.textLayoutValidFrom = this.textFeedbackRevision + 1;
        }
    }

    textDelete(id: number) {
        this.textStates.delete(id);
        this.pendingTextPresentation.delete(id);
        let oldNode = this.nodesLookup.get(id);
        this.resizeObserver.unobserve(oldNode!);
        if (oldNode){
            let parent = oldNode.parentElement;
            parent!.removeChild(oldNode);
            this.forgetNativeElement(id);
        }
    }

    frameCreate(patch: AnyCreatePatch) {
        console.assert(patch.id != null);
        this.layers.addContainer(patch.id!, patch.parentFrame);
    }

    frameUpdate(patch: FrameUpdatePatch) {
        console.assert(patch.id != null);
        this.updatePresentationRecord(
            patch.id!,
            patch.presentedBounds,
            patch.presentedClipBounds,
        );
        if (patch.inlineSession != null) {
            // InlineFrame publishes a complete placement with every session
            // update. It is a native leaf clipped by its enclosing Frames.
            const id = patch.id!;
            const url = localPreview(patch.inlineSession, window.location);
            if (!url) {
                this.detachInlineFrame(id);
                return;
            }
            let leaf = this.nodesLookup.get(id);
            if (!leaf) {
                leaf = document.createElement("div");
                leaf.className = NATIVE_LEAF_CLASS;
                leaf.setAttribute("pax_id", String(id));
                leaf.appendChild(createInlineFrame());
                this.nodesLookup.set(id, leaf);
            }
            this.applyLeafPlacement(leaf, patch);
            updateCommonProps(leaf, {
                size_x: patch.sizeX, size_y: patch.sizeY,
                transform: patch.transform, transform_scroller: patch.transformScroller,
                opacity: patch.opacity,
            });
            presentInlineFrame(leaf, url, !!patch.inputPassthrough || patch.opacity === 0);
            return;
        }
        // defer debug overlay until after layout updates
        this.applyContainerPlacement(patch.id!, patch);

        let styles: Partial<ContainerStyle> = {};
         if (patch.sizeX != null) {
             styles.width = patch.sizeX;
         }
         if (patch.sizeY != null) {
             styles.height = patch.sizeY;
         }
         if (patch.transform != null) {
            styles.transform = patch.transform;
         }
         if (patch.transformScroller !== undefined) styles.transformScroller = patch.transformScroller;
         if (patch.clipContent != null) {
             styles.clipContent = patch.clipContent;
         }
         if (patch.clipPath != null) {
             styles.clipPath = patch.clipPath;
         }
         if (patch.clipIsRect != null) styles.clipIsRect = patch.clipIsRect;
         if (patch.opacity != null) {
             styles.opacity = patch.opacity;
         }
         if (patch.borderRadius != null) {
             styles.borderRadius = patch.borderRadius;
         }
        
        this.layers.updateContainer(patch.id!, styles);
    }

    private detachInlineFrame(id: number) {
        const leaf = this.nodesLookup.get(id);
        if (leaf) {
            leaf.remove();
            this.forgetNativeElement(id);
        }
    }

    frameDelete(id: number) {
        this.detachInlineFrame(id);
        this.presentationRecords.delete(id);
        this.layers.removeContainer(id);
    }

    private getScrollerIdFromLeaf(leaf: HTMLElement) {
        let id = Number.parseInt(leaf.getAttribute("pax_id") ?? "", 10);
        return Number.isFinite(id) ? id : undefined;
    }

    private getScrollerInnerPane(leaf: HTMLElement) {
        let scrollerId = this.getScrollerIdFromLeaf(leaf);
        let hosts = scrollerId != null ? this.scrollerHosts.get(scrollerId) : undefined;
        return hosts?.innerPane
            ?? (leaf.querySelector(`:scope > .${INNER_PANE}`) as HTMLElement | null);
    }

    private getScrollerCanvasHost(leaf: HTMLElement) {
        let scrollerId = this.getScrollerIdFromLeaf(leaf);
        let hosts = scrollerId != null ? this.scrollerHosts.get(scrollerId) : undefined;
        return hosts?.canvasHost
            ?? (leaf.querySelector(`:scope > .${INNER_PANE} > [data-role="scroller-canvas-host"]`) as HTMLElement | null);
    }

    private getScrollerContentHost(leaf: HTMLElement) {
        let scrollerId = this.getScrollerIdFromLeaf(leaf);
        let hosts = scrollerId != null ? this.scrollerHosts.get(scrollerId) : undefined;
        return hosts?.contentHost
            ?? (leaf.querySelector(`:scope > .${INNER_PANE} > [data-role="scroller-content-host"]`) as HTMLElement | null);
    }

    private getScrollerSnapHost(leaf: HTMLElement) {
        let scrollerId = this.getScrollerIdFromLeaf(leaf);
        let hosts = scrollerId != null ? this.scrollerHosts.get(scrollerId) : undefined;
        return hosts?.snapHost
            ?? (leaf.querySelector(`:scope > .${INNER_PANE} > [data-role="scroller-snap-host"]`) as HTMLElement | null);
    }

    private ensurePageSnapHost(): HTMLDivElement | null {
        if (this.mount == null) {
            return null;
        }
        if (this.pageSnapHost != null) {
            return this.pageSnapHost;
        }
        let host = document.createElement("div");
        host.dataset.role = "page-scroll-snap-host";
        host.style.position = "absolute";
        host.style.top = "0";
        host.style.left = "0";
        host.style.width = "1px";
        host.style.height = "1px";
        host.style.pointerEvents = "none";
        host.style.zIndex = "0";
        this.mount.appendChild(host);
        this.pageSnapHost = host;
        return host;
    }

    private getParentScrollerId(hosts: ScrollerDomHosts) {
        let parentLeaf = hosts.leaf.parentElement?.closest(`.${SCROLLER_CONTAINER}`);
        if (!(parentLeaf instanceof HTMLElement)) {
            return undefined;
        }
        let parentId = parseInt(parentLeaf.getAttribute("pax_id") ?? "", 10);
        if (!Number.isFinite(parentId) || parentId === hosts.id) {
            return undefined;
        }
        return parentId;
    }

    // Measure clips only. Ancestor viewports are deliberately not folded into
    // this clip: that would erase future child exposure before Rust can plan it.
    private getIntermediateScrollerClip(hosts: ScrollerDomHosts, parentId?: number,
        measure = (element: HTMLElement) => element.getBoundingClientRect()): AxisAlignedRect | undefined {
        const stop = parentId == null ? this.mount : this.scrollerHosts.get(parentId)?.leaf;
        let clip: AxisAlignedRect | undefined;
        for (let node = hosts.leaf.parentElement; node && node !== stop && node !== this.mount; node = node.parentElement) {
            const style = node.style;
            if (/hidden|clip|scroll|auto/.test(style.overflow + style.overflowX + style.overflowY)) {
                const r = measure(node);
                clip = clip ? intersectRects(clip, r) : {left:r.left, top:r.top, right:r.right, bottom:r.bottom};
            }
            if (node.dataset.clipBounds) {
                const r = JSON.parse(node.dataset.clipBounds) as AxisAlignedRect;
                const origin = measure(node);
                const bounds = {left:r.left + origin.left, top:r.top + origin.top,
                    right:r.right + origin.left, bottom:r.bottom + origin.top};
                clip = clip ? intersectRects(clip, bounds) : bounds;
            }
        }
        return clip;
    }

    invalidateSurfaceHostObservation() {
        this.surfaceHostObservation = undefined;
    }

    private surfaceHostViewportKey() {
        const v = window.visualViewport;
        return [window.innerWidth, window.innerHeight, window.scrollX, window.scrollY,
            v?.width, v?.height, v?.offsetLeft, v?.offsetTop, v?.pageLeft, v?.pageTop, v?.scale].join(":");
    }

    private observeSurfaceHosts(viewportKey: string) {
        // Read each shared ancestor once within this read-only geometry pass.
        // Reuse only between application frames, after native input sampling.
        // Scroll/resize/native patches invalidate this observation explicitly;
        // the Rust canvas-plan generation alone cannot prove DOM geometry stable.
        const bounds = new Map<HTMLElement, DOMRect>();
        const measure = (element: HTMLElement) => {
            let rect = bounds.get(element);
            if (!rect) { rect = element.getBoundingClientRect(); bounds.set(element, rect); }
            return rect;
        };
        const candidates = new Map<number, ScrollerWarmCandidate>();
        const geometry: string[] = [];
        const rows = new Float64Array(this.scrollerHosts.size * HOST_ROW_WIDTH);
        const edges = (r: AxisAlignedRect) => [r.left,r.top,r.right,r.bottom];
        const sample = this.preparationViewport();
        const viewport = edges(sample.bounds);
        const pageContent = this.activePageScrollScrollerId == null ? undefined
            : this.scrollerHosts.get(this.activePageScrollScrollerId)?.contentHost;
        // A parent and its descendants need the same geometry sample. Mixing
        // an applied transform with a delayed DOM rect can clip out the child.
        const parents = sample.ios ? new Map<number, number | undefined>() : undefined;
        if (parents) {
            for (const [id, hosts] of this.scrollerHosts) parents.set(id, this.getParentScrollerId(hosts));
        }
        const nonLeaves = parents && new Set(parents.values());
        for (const [id,hosts] of this.scrollerHosts) {
            const state = this.scrollerMeasurementStates.get(id);
            if (!state) continue;
            const parentId = parents ? parents.get(id) : this.getParentScrollerId(hosts);
            const hasChildren = nonLeaves?.has(id);
            const outer = parents && !sample.pageScroll && parentId != null && !hasChildren && parents.get(parentId) == null
                ? this.scrollerHosts.get(parentId) : undefined;
            const bounds = this.preparationBounds(id, hosts.leaf, state, sample, measure, outer, hasChildren);
            const width = state.viewportWidth ?? hosts.leaf.clientWidth;
            const height = state.viewportHeight ?? hosts.leaf.clientHeight;
            const incoming = this.presentation?.incomingContentSize?.(id);
            const contentWidth = incoming?.width ?? state.contentWidth;
            const contentHeight = incoming?.height ?? state.contentHeight;
            let clip = this.getIntermediateScrollerClip(hosts,parentId,measure);
            // Delegated pages use document coordinates for viewport, bounds and clips.
            if (clip && sample.pageScroll) {
                const p = sample.pageScroll;
                clip = {left:clip.left+p.scrollX, right:clip.right+p.scrollX,
                    top:clip.top+p.scrollY, bottom:clip.bottom+p.scrollY};
            }
            // PreparationSnapshot::with_rows reads the whole observation in one
            // copy. Presence flags keep zero IDs, empty clips and NaNs distinct.
            const row = geometry.length * HOST_ROW_WIDTH;
            const projection = state.presentationProjection;
            const basis = projection ? [1,0,0,1] : state.transform ??
                [rectWidth(bounds)/Math.max(1,width),0,0,rectHeight(bounds)/Math.max(1,height)];
            if (basis.length < 4 || (projection && projection.length !== 16)) {
                throw new Error("invalid preparation host transform");
            }
            rows.set([id, Number(parentId != null), parentId ?? 0,
                bounds.left, bounds.top, bounds.right, bounds.bottom, width, height,
                contentWidth ?? width, contentHeight ?? height,
                state.contentOriginX ?? 0, state.contentOriginY ?? 0,
                state.lastMeasuredPresentationScrollX, state.lastMeasuredPresentationScrollY,
                basis[0], basis[1], basis[2], basis[3], Number(!!clip)], row);
            if (clip) rows.set(edges(clip), row + 20);
            if (projection) {
                rows[row + 24] = 1;
                rows.set(projection, row + 25);
                // The runtime omits delegated scroll from descendants' poses.
                // Only the page viewport itself and fixed branches still need
                // a window-to-document translation, applied before division by w.
                if (sample.pageScroll && !pageContent?.contains(hosts.leaf)) {
                    for (let i = row + 25; i < row + HOST_ROW_WIDTH; i += 4) {
                        rows[i] += sample.pageScroll.scrollX * rows[i + 3];
                        rows[i + 1] += sample.pageScroll.scrollY * rows[i + 3];
                    }
                }
            }
            // A view change invalidates motion history. Only observed local scroll deltas predict scrolling.
            geometry.push([parentId,width,height,contentWidth,contentHeight,...(state.transform ?? [])].join(':'));
            candidates.set(id,{id,hosts,state,parentId,intent:'cold',
                visibleBounds:{left:0,top:0,right:0,bottom:0},distance:0,
                mandatory:state.isRootScroller || state.delegatesToPageScroll});
        }
        return {candidates, geometry, rows: rows.subarray(0, geometry.length * HOST_ROW_WIDTH), viewport, viewportKey};
    }

    private buildWarmScrollerCandidates(now: number, continuation = false) {
        const start = this.surfaceTrace ? performance.now() : 0;
        const viewportKey = this.surfaceHostViewportKey();
        const reused = continuation && this.surfaceHostObservation?.viewportKey === viewportKey;
        const observation = reused ? this.surfaceHostObservation!
            : this.observeSurfaceHosts(viewportKey);
        this.surfaceHostObservation = observation;
        const {candidates, geometry, rows, viewport} = observation;
        if (this.surfaceTrace) {
            this.recordSurfaceFramePhase(reused ? "surface.geometry_reused" : "surface.geometry",
                performance.now() - start);
        }
        const prepareStart = this.surfaceTrace ? performance.now() : 0;
        // Geometry reuse does not freeze policy. Every opportunity observes new
        // submissions and current time (intent decay, reversal protection, and
        // preparation horizon), then admission sees current physical capacity.
        const readiness: [string, number][] = [];
        const sampled: HTMLCanvasElement[] = [];
        this.canvases.forEach((canvas, id) => {
            const d = canvas.dataset;
            if (d.surfacePreparationLatency != null || !d.surfaceContentRevision
                || d.surfaceSubmittedRevision !== d.surfaceContentRevision
                || d.surfacePreparedAt == null) return;
            readiness.push([`${id}:${d.surfaceGeneration}:${d.surfaceContentRevision}`,
                Math.max(0, now - Number(d.surfacePreparedAt))]);
            sampled.push(canvas);
        });
        const prepared = this.chassis!.prepare_surface_hosts({version:1,now,viewport,hosts:geometry,rows,readiness,
            trackMountExposure: this.onAdmissionScroll !== undefined,
            idleBeforeScroll: this.idleBeforeScroll?.() === true});
        // A successful observation consumes the sample. A new assignment or
        // content revision clears it, including when a pooled canvas is reused.
        sampled.forEach((canvas, i) => { canvas.dataset.surfacePreparationLatency = String(readiness[i][1]); });
        if (this.mount && prepared.length) {
            const horizon = String(prepared[0].horizonMs);
            if (this.mount.dataset.surfacePreparationHorizon !== horizon) {
                this.mount.dataset.surfacePreparationHorizon = horizon;
            }
        }
        for (const p of prepared) {
            const c = candidates.get(p.id)!;
            const previous = c.hosts.canvasHost.dataset.preparationRejection;
            if (p.unavailableReason) {
                if (previous !== p.unavailableReason) {
                    this.surfaceTrace?.record('preparation-branch-rejected', {
                        id: p.id, reason: p.unavailableReason,
                    });
                    c.hosts.canvasHost.dataset.preparationRejection = p.unavailableReason;
                }
            } else if (previous) {
                delete c.hosts.canvasHost.dataset.preparationRejection;
                this.surfaceTrace?.record('preparation-branch-recovered', {id: p.id});
            }
            const [left,top,right,bottom] = p.visible ?? EMPTY_COVERAGE;
            c.visibleBounds = {left,top,right,bottom};
            const hasPreparedArea = p.prepared && p.prepared[2] > p.prepared[0] && p.prepared[3] > p.prepared[1];
            c.intent = right > left && bottom > top ? 'active'
                : hasPreparedArea || p.returnRegion !== undefined ? 'prewarm' : 'cold';
            // An offscreen carousel can initialize or recenter itself while the
            // reader is still at the hero. Use the same recursive clip as tiles
            // before promoting that scroller's first observed movement.
            if (c.state.admissionScrollPending && c.intent === 'active') {
                c.state.admissionScrollPending = false;
                this.onAdmissionScroll?.(c.id, p.disjointScroll === true);
            }
            c.coverageKey = `${p.unavailableReason ?? ''}|${p.prepared?.join(',') ?? '0,0,0,0'}`;
            if (p.returnRegion) c.coverageKey += `|${p.returnRegion.join(',')}`;
        }
        if (this.surfaceTrace) this.recordSurfaceFramePhase("surface.prepare",
            performance.now() - prepareStart);
        return {candidates, viewport, prepared};
    }

    private preparationViewport(): SurfaceViewport {
        const ios = isIOSWebKitBrowser();
        if (this.activePageScrollScrollerId != null) {
            const pageScroll = this.readPageScrollPosition();
            const visible = this.readVisiblePageViewport(pageScroll);
            const left = pageScroll.scrollX + visible.offsetX;
            const top = pageScroll.scrollY + visible.offsetY;
            return {ios, pageScroll, bounds: {left, top, right: left + visible.width, bottom: top + visible.height}};
        }
        // DOM rectangles use layout-viewport coordinates, including when pinch zoom
        // exposes an offset subrectangle of that viewport.
        const visual = window.visualViewport;
        const left = visual?.offsetLeft ?? 0, top = visual?.offsetTop ?? 0;
        return {ios, bounds: {left, top, right: left + (visual?.width ?? window.innerWidth),
            bottom: top + (visual?.height ?? window.innerHeight)}};
    }

    private preparationBounds(id: number, leaf: HTMLElement, state: ScrollerMeasurementState,
        sample: SurfaceViewport, measure: (element: HTMLElement) => AxisAlignedRect,
        outer?: ScrollerDomHosts, hasChildren = false): AxisAlignedRect {
        if (sample.pageScroll) {
            const {scrollX, scrollY} = sample.pageScroll;
            if (id === this.activePageScrollScrollerId) {
                // In document coordinates the browser viewport moves while its content stays put.
                return {left: scrollX, top: scrollY,
                    right: Math.max(scrollX + (state.viewportWidth ?? leaf.clientWidth), sample.bounds.right),
                    bottom: Math.max(scrollY + (state.viewportHeight ?? leaf.clientHeight), sample.bounds.bottom)};
            }
            // iOS WebKit can pair the latest document offset with the previous
            // frame's rect for a fixed sibling. For direct root leaves, the
            // translation applied by Pax is already in layout viewport space.
            const {viewportWidth, viewportHeight, transform} = state;
            if (sample.ios && !hasChildren && state.isRootScroller && isTranslatedScroller(state)
                && viewportWidth != null && viewportHeight != null
                && viewportWidth > 0 && viewportHeight > 0
                && leaf.parentElement?.parentElement === this.mount
                && leaf.matches('.pax-mount[data-viewport-height] > .native-overlay > .native-leaf:not([data-page-scroll-delegated])')) {
                const left = scrollX + transform[4], top = scrollY + transform[5];
                return {left, top, right: left + viewportWidth, bottom: top + viewportHeight};
            }
            const rect = measure(leaf);
            return {left: rect.left + scrollX, top: rect.top + scrollY,
                right: rect.right + scrollX, bottom: rect.bottom + scrollY};
        }
        if (sample.ios) {
            // The outer scroller can move between publications. Only combine
            // a live shelf with its parent in the same coordinates. An embedded
            // mount can report placement relative to the mount, not the page.
            if (outer && !state.isRootScroller && isTranslatedScroller(state)
                && isTranslatedScroller(this.scrollerMeasurementStates.get(outer.id))) {
                const record = this.presentationRecords.get(outer.id);
                if (!record?.presentedBounds || !record.presentedClipBounds
                    || sameScrollerBounds(measure(outer.leaf), record.presentedBounds)) return measure(leaf);
            }
            const record = this.presentationRecords.get(id);
            if (record?.presentedBounds && record.presentedClipBounds) return record.presentedBounds;
        }
        // Rust intersects the viewport, nested hosts and intervening clips in one coordinate system.
        return measure(leaf);
    }

    private updatePresentationRecord(
        id: number,
        presentedBounds?: number[] | null,
        presentedClipBounds?: number[] | null,
    ) {
        let record = this.presentationRecords.get(id) ?? {};
        if (presentedBounds != null) {
            record.presentedBounds = rectFromMessageBounds(presentedBounds);
        }
        if (presentedClipBounds != null) {
            record.presentedClipBounds = rectFromMessageBounds(presentedClipBounds);
        }
        this.presentationRecords.set(id, record);
    }

    private parkScrollerHosts(hosts: ScrollerDomHosts) {
        if (
            hosts.parked
            && hosts.canvasHost.dataset.renderState === "parked"
            && hosts.contentHost.dataset.renderState === "parked"
        ) {
            return;
        }
        hosts.parked = true;
        hosts.canvasHost.dataset.renderState = "parked";
        hosts.contentHost.dataset.renderState = "parked";
        hosts.canvasHost.style.visibility = "hidden";
        hosts.contentHost.style.visibility = "hidden";
        this.surfacePlanPending = true;
    }

    private unparkScrollerHosts(hosts: ScrollerDomHosts) {
        if (!hosts.parked) {
            return;
        }
        hosts.parked = false;
        hosts.canvasHost.dataset.renderState = "active";
        hosts.contentHost.dataset.renderState = "active";
        hosts.canvasHost.style.visibility = "";
        hosts.contentHost.style.visibility = "";
        this.surfacePlanPending = true;
    }

    private promoteScrollerHosts(hosts: ScrollerDomHosts) {
        if (hosts.warmed) {
            return false;
        }
        hosts.warmed = true;
        hosts.canvasHost.dataset.warmState = "warm";
        this.surfacePlanPending = true;
        return true;
    }

    private demoteScrollerHosts(hosts: ScrollerDomHosts) {
        this.parkScrollerHosts(hosts);
        if (!hosts.warmed) {
            return false;
        }
        hosts.warmed = false;
        hosts.canvasHost.dataset.warmState = "cold";
        this.surfacePlanPending = true;
        return true;
    }

    private candidatePlan(layerId: number, basis?: number[], now = 0, coverageKey = '') {
        this.layerCanvasBasisCache ??= new Map();
        const key = basis?.join(',') + '|' + coverageKey;
        if (basis && (this.layerCanvasBasisCache.get(layerId) !== key
            || this.layerCanvasPlanCache.get(layerId)?.densityPending)) {
            this.layerCanvasPlanCache.delete(layerId);
            this.layerCanvasBasisCache.set(layerId, key);
        }
        if (!this.layerCanvasPlanCache.has(layerId)) {
            const b = basis ?? [1, 0, 0, 1];
            this.layerCanvasPlanCache.set(layerId,
                this.chassis?.get_layer_canvas_plan_for_transform(layerId, b[0], b[1], b[2], b[3], now) ?? null);
        }
        return this.layerCanvasPlanCache.get(layerId);
    }

    private syncWarmScrollerHosts(continuation = false, densityReplanned = false, now = performance.now()): boolean {
        let observation;
        try { observation = this.buildWarmScrollerCandidates(now, continuation); }
        catch (error) {
            // Incomplete measurements must not retire compatible survivors.
            this.surfacePlanPending = true;
            this.invalidateSurfaceHostObservation();
            this.surfaceTrace?.record('preparation-rejected', {reason:String(error)});
            return false;
        }
        const {candidates: hosts, viewport, prepared} = observation;
        const admissionStart = this.surfaceTrace ? performance.now() : 0;
        const candidates: SurfaceCandidate[] = [];
        const owners = new Map<number, ScrollerWarmCandidate>();
        const ownerIds = new Set<number>();
        const ambiguousOwners = new Set<number>();
        const layerIds = this.canvasOwners ? Array.from(this.canvasOwners.keys()) : this.layers.layerIds();
        if (this.canvasOwners) {
            this.canvasOwners.forEach((id, layer) => {
                const host = id == null ? undefined : hosts.get(id);
                if (host) {
                    if (ownerIds.has(host.id)) ambiguousOwners.add(host.id);
                    ownerIds.add(host.id);
                    owners.set(layer, host);
                }
            });
        } else {
            for (const host of hosts.values()) {
                for (const layer of this.layers.estimateScrollerIslandOwnedLayers(host.id, host.state.contentLayerId)) {
                    owners.set(layer, host);
                }
            }
        }
        for (const host of hosts.values()) {
            const visible = String(rectWidth(host.visibleBounds) > 0 && rectHeight(host.visibleBounds) > 0);
            const canvasHost = host.hosts.canvasHost;
            if (canvasHost.dataset.viewportVisible !== visible) {
                canvasHost.dataset.viewportVisible = visible;
            }
        }
        const pendingLayers = new Set<number>();
        const canvasDemand = new Set<number>();
        const liveLayers = new Set(layerIds);
        this.layerCanvasBasisCache?.forEach((_basis, id) => {
            if (!liveLayers.has(id)) this.layerCanvasBasisCache.delete(id);
        });
        for (const layerId of layerIds) {
            const host = owners.get(layerId);
            // A folded pane can be magnified while its aperture is empty.
            // Sampling that scale would oversize the first visible backing.
            // Drop the basis so reopening at the same transform replans too.
            if (host?.intent === "cold" && (host.state.viewportWidth === 0 || host.state.viewportHeight === 0)) {
                this.layerCanvasPlanCache.set(layerId, {layerId, active: false, surfaces: []});
                this.layerCanvasBasisCache?.delete(layerId);
                continue;
            }
            const plan = this.candidatePlan(layerId, host?.state.presentationProjection ?? host?.state.transform?.slice(0, 4) ?? [1, 0, 0, 1], now, host?.coverageKey);
            if (!plan) { pendingLayers.add(layerId); continue; }
            if (host?.intent === "cold") continue;
            if (host && plan.surfaces.length) canvasDemand.add(host.id);
            for (const surface of plan.surfaces) {
                const installed = this.canvases.get(surface.id);
                const retained = installed?.dataset.hostSignature === surface.hostSignature
                    && installed?.dataset.transformSignature === surface.transformSignature
                    && installed?.dataset.surfaceSignature === surface.surfaceSignature;
                const ready = !!retained && !!installed?.dataset.surfaceContentRevision
                    && installed.dataset.surfaceSubmittedRevision === installed.dataset.surfaceContentRevision;
                const displayedCell = host && this.canvasOwners && !ambiguousOwners.has(host.id)
                    ? this.presentation?.displayedCell(host.hosts.canvasHost, surface, ready) : undefined;
                candidates.push({layerId, branch: host?.id ?? -1, surface, displayedCell, rank: {
                    coverage: 0, distance: 0, retained, ready,
                }});
            }
        }
        // Unknown plans preserve installed surfaces and reserve their slots.
        // Retiring async leases remain physically unavailable in CanvasPool;
        // the coordinator records any desired-but-unallocated assignments.
        let pendingCount = 0;
        let pendingPixels = 0;
        this.canvases.forEach(canvas => {
            if (pendingLayers.has(Number(canvas.dataset.layerId))) {
                pendingCount++;
                pendingPixels += Math.max(canvas.width * canvas.height,
                    Number(canvas.dataset.expectedBackingWidth ?? 0) * Number(canvas.dataset.expectedBackingHeight ?? 0));
            }
        });
        const resources = this.canvasPool?.capacitySnapshot();
        const density = this.devicePixelRatio;
        const [left, top, right, bottom] = viewport;
        const idleBeforeScroll = pendingLayers.size === 0 && this.idleBeforeScroll?.() === true;
        const shared = this.chassis!.schedule_surfaces({version: 2, now, idleBeforeScroll,
            layers: layerIds,
            capacity: Math.max(0, browserCanvasPoolBudget() - pendingCount - (resources?.retiring ?? 0)),
            resources: {viewportPixels: Math.ceil((right - left) * density)
                    * Math.ceil((bottom - top) * density),
                unreleasedPixels: pendingPixels + (resources?.retiringPixels ?? 0),
                unavailableSurfaces: pendingCount + (resources?.retiring ?? 0)},
            candidates: candidates.map(c => ({id: c.surface.id, layerId: c.layerId,
                owner: c.branch < 0 ? null : c.branch,
                rect: [c.surface.left, c.surface.top, c.surface.left + c.surface.width, c.surface.top + c.surface.height],
                retained: !!c.rank.retained, ready: !!c.rank.ready, displayed: !!c.displayedCell,
                published: idleBeforeScroll && !!c.rank.ready && !!this.presentation?.hasPublished(this.canvases.get(c.surface.id)!),
                pixels: (c.surface.backingWidth ?? 0) * (c.surface.backingHeight ?? 0)}))});
        if (shared.densityReplan && !densityReplanned) {
            this.layerCanvasPlanCache.clear();
            return this.syncWarmScrollerHosts(continuation, true, now);
        }
        const decision = materializeSurfaceSchedule(candidates, shared);
        this.surfaceAdmissionComplete = !decision.overloaded && !pendingLayers.size
            && !prepared.some(host => host.unavailableReason);
        if (this.presentation) {
            const cells = new Map<HTMLCanvasElement, string>();
            for (const c of decision.admitted) if (c.displayedCell) cells.set(c.displayedCell, c.surface.id);
            this.presentation.selectDisplayedCells(cells);
        }
        if (this.surfaceTrace) this.recordSurfaceFramePhase("surface.admission",
            performance.now() - admissionStart);
        this.canvasPool?.setBackingLimit(shared.backingLimit);
        if (this.surfaceTrace) {
            this.surfaceTrace.observeDemand(candidates, decision.denied);
            if (this.surfaceTrace.capturing) this.surfaceTrace.captureCoverage(candidates, decision.denied, this.canvases,
                // Tile descriptors and required coverage share the owner's content coordinates.
                new Map(prepared.map(host => [host.id, host.required ?? EMPTY_COVERAGE])),
                [0,0,window.innerWidth,window.innerHeight]);
            this.surfaceTrace.recordAdmission(decision.admitted, decision.denied, {
                pendingCount, pendingLayers: [...pendingLayers], resources,
                borrowedForwardPixels: shared.borrowedForwardPixels,
                borrowedReversePixels: shared.borrowedReversePixels, borrowingLimit: shared.borrowingLimit,
                borrowedOtherPixels: shared.borrowedOtherPixels,
                backingPixels: decision.backingPixels,
                optionalPixels: shared.optionalPixels});
        }
        this.admittedPlans = decision.plans;
        const selectedHosts = new Set<number>();
        for (const candidate of decision.admitted) {
            let host = owners.get(candidate.layerId);
            while (host && !selectedHosts.has(host.id)) {
                selectedHosts.add(host.id);
                host = host.parentId == null ? undefined : hosts.get(host.parentId);
            }
        }
        const pendingHosts = new Set(Array.from(pendingLayers, id => owners.get(id)));
        for (const host of hosts.values()) {
            const pending = this.canvasOwners ? pendingHosts.has(host)
                : this.layers.estimateScrollerIslandOwnedLayers(host.id, host.state.contentLayerId)
                    .some(layer => pendingLayers.has(layer));
            if (pending) continue;
            // Native text can own a layer without requesting a single canvas.
            // Waiting for that layer to win a tile hides the text until entry.
            const nativeOnly = host.intent === "prewarm" && !canvasDemand.has(host.id);
            if (selectedHosts.has(host.id) || host.mandatory || host.intent === "active" || nativeOnly) {
                this.promoteScrollerHosts(host.hosts);
                // Warm pixels must already be presentable when the native
                // compositor scrolls them into view, before the next JS tick.
                // Ancestor scroller/Frame clips provide the visibility boundary;
                // a CSS hidden flag here defeats advance preparation entirely.
                this.unparkScrollerHosts(host.hosts);
            } else this.demoteScrollerHosts(host.hosts);
        }
        // Timed density settlement can change geometry without a new plan
        // generation or admission rank. Compare the actual installation contract.
        // Funding has to reach the renderer, but changing it alone does not
        // change a canvas's DOM configuration or physical assignment.
        const borrowers = (shared.borrowed ?? []).map((i: number) => candidates[i].surface.id).sort();
        const signature = [...decision.plans.values()].map(canvasPlanSignature).join("|")
            + "#borrowed=" + borrowers.join(",");
        if (signature !== this.lastAdmissionSignature) {
            this.lastAdmissionSignature = signature;
            this.surfacePlanPending = true;
        }
        if (this.mount && this.surfaceTrace) {
            this.mount.dataset.surfaceDemand = String(candidates.length);
            this.mount.dataset.surfaceAdmitted = String(decision.admitted.length);
            this.mount.dataset.surfaceBudgetState = decision.overloaded ? "visible-demand-exceeds-budget" : "within-budget";
            this.mount.dataset.surfaceBackingBytesEstimate = String(decision.backingPixels * 4);
            this.mount.dataset.surfaceOptionalPixels = String(shared.optionalPixels);
            this.mount.dataset.surfaceOptionalLimit = String(shared.optionalLimit);
            this.mount.dataset.surfaceBackingLimit = String(shared.backingLimit);
            this.mount.dataset.surfaceBorrowedForwardPixels = String(shared.borrowedForwardPixels);
            this.mount.dataset.surfaceBorrowedReversePixels = String(shared.borrowedReversePixels);
            this.mount.dataset.surfaceBorrowedOtherPixels = String(shared.borrowedOtherPixels);
        }
        return true;
    }

    get tileObserver() { return this.surfaceTrace?.observeTile; }
    get publicationCapture() { return this.surfaceTrace?.publicationCapture; }
    beginTraceFrame(epoch: number) { this.surfaceTrace?.beginFrame(epoch); }

    recordSurfaceFramePhase(phase: string, duration: number) {
        this.surfaceTrace?.recordPhase(phase,duration);
    }

    recordRenderWork(report: object, hostElapsedMs: number) {
        this.surfaceTrace?.recordRenderWork(report, hostElapsedMs);
    }

    private lastInputWork = '';
    recordInputQueryWork(report: InputQueryWork | undefined) {
        // An older cartridge can still be inspected by a newer dev interface.
        if (!report) return;
        const key = JSON.stringify(report);
        if (key !== this.lastInputWork) {
            this.surfaceTrace?.record('input-query-work', {...report});
            this.lastInputWork = key;
        }
    }

    recordNativeMessageBatch(types: import('./native-message-profile').NativeMessageTiming[]) {
        this.surfaceTrace?.recordNativeMessageBatch(types);
    }

    recordWheelInput(sample: import('../events/listeners').WheelInputSample) {
        this.surfaceTrace?.recordWheelInput(sample);
    }

    private lastCompositingWork?: {passes: number; rebuilds: number; structural_reconciliations: number; records_retained: number; topology_nodes_visited?: number; topology_nodes_reused?: number; orders_updated: number; records_updated: number; masks_evaluated: number; mask_candidates: number};
    recordSurfaceCompositing(report: {passes: number; rebuilds: number; structural_reconciliations: number; records_retained: number; topology_nodes_visited?: number; topology_nodes_reused?: number; orders_updated: number; records_updated: number; masks_evaluated: number; mask_candidates: number; rebuild_reason: string | null; rebuild_node: number | null; rebuild_origins?: unknown}, phases: [string, number][] = []) {
        if (!this.surfaceTrace) return;
        const previous = this.lastCompositingWork;
        if (previous?.passes === report.passes) return;
        const delta = {
            passes: report.passes - (previous?.passes ?? 0),
            rebuilds: report.rebuilds - (previous?.rebuilds ?? 0),
            structural_reconciliations: report.structural_reconciliations - (previous?.structural_reconciliations ?? 0),
            records_retained: report.records_retained - (previous?.records_retained ?? 0),
            topology_nodes_visited: (report.topology_nodes_visited ?? 0) - (previous?.topology_nodes_visited ?? 0),
            topology_nodes_reused: (report.topology_nodes_reused ?? 0) - (previous?.topology_nodes_reused ?? 0),
            orders_updated: report.orders_updated - (previous?.orders_updated ?? 0),
            records_updated: report.records_updated - (previous?.records_updated ?? 0),
            masks_evaluated: report.masks_evaluated - (previous?.masks_evaluated ?? 0),
            mask_candidates: report.mask_candidates - (previous?.mask_candidates ?? 0),
        };
        this.surfaceTrace.record('occlusion-work', {...report, delta,
            // Historical rebuild metadata is not a cause for this pass.
            rebuild_reason: delta.rebuilds || delta.structural_reconciliations ? report.rebuild_reason : null,
            rebuild_node: delta.rebuilds ? report.rebuild_node : null,
            rebuild_node_info: delta.rebuilds && report.rebuild_node != null
                ? this.chassis?.inspect_node?.(report.rebuild_node) : undefined,
            rebuild_origins: delta.rebuilds || delta.structural_reconciliations ? report.rebuild_origins : [],
            phases: delta.rebuilds || delta.structural_reconciliations
                ? phases.filter(([phase]) => phase === 'occlusion' || phase.startsWith('occlusion.'))
                : undefined,
        });
        this.lastCompositingWork = {...report};
    }

    recordSurfaceCompletionRequest(outcome: 'disposed' | 'coalesced' | 'used' | 'queued') {
        this.surfaceTrace?.recordCompletionRequest(outcome);
    }

    syncRenderSurfaceLayouts(continuation = false) {
        this.surfaceCoordinator ??= new SurfaceCoordinator(this.canvases, this.layers,
            layers => this.requestLayerSurfaceRefresh(layers),
            snapshot => this.chassis?.install_surface_plan?.(snapshot),
            () => this.chassis?.begin_surface_plan?.(), this.surfaceTrace,
            () => this.canvasPool?.capacitySnapshot());
        this.syncBackingDensity();
        let layerCanvasPlanGeneration = this.chassis?.layer_canvas_plan_generation() ?? -1;
        let policyRevision = this.chassis?.surface_policy_revision?.() ?? 0;
        const devicePixelRatio = this.devicePixelRatio;
        let planInputsChanged =
            this.lastLayerCanvasPlanGeneration !== layerCanvasPlanGeneration
            || this.lastSurfacePolicyRevision !== policyRevision
            || this.lastLayerCanvasPlanDevicePixelRatio !== devicePixelRatio;
        if (planInputsChanged) {
            if (this.mount?.hasAttribute("data-pax-private-tiles")) {
                this.canvasOwners = this.chassis!.layer_canvas_owners();
                this.layers.setCanvasOwners(this.canvasOwners);
            }
            this.layerCanvasPlanCache.clear();
        }
        if (!continuation || planInputsChanged) this.invalidateSurfaceHostObservation();
        if (!this.syncWarmScrollerHosts(continuation)) return;
        const configurationStart = this.surfaceTrace ? performance.now() : 0;
        let backingMismatchLayers = this.surfaceCoordinator.collectBackingMismatchLayers();
        if (backingMismatchLayers.size > 0) {
            this.surfacePlanPending = true;
        }
        if (
            !this.surfacePlanPending
            && !this.surfaceCapacityPending
            && !planInputsChanged
        ) {
            if (this.surfaceTrace) this.recordSurfaceFramePhase("surface.configuration",
                performance.now() - configurationStart);
            return;
        }
        this.lastLayerCanvasPlanGeneration = layerCanvasPlanGeneration;
        this.lastSurfacePolicyRevision = policyRevision;
        this.lastLayerCanvasPlanDevicePixelRatio = devicePixelRatio;
        this.surfaceCoordinator.sync((layerId) => {
            if (!this.chassis) return undefined;
            const plan = this.candidatePlan(layerId);
            if (!plan) return undefined;
            return this.admittedPlans.get(layerId) ?? {layerId, active: false, surfaces: []};
        });
        this.surfacePlanPending = false;
        this.surfaceCapacityPending = false;
        if (this.surfaceTrace) this.recordSurfaceFramePhase("surface.configuration",
            performance.now() - configurationStart);
    }

    private requestLayerSurfaceRefresh(layers: number[]) {
        if (!this.chassis) {
            return;
        }
        // Surface host/layout changes are fed back through the interrupt seam so the engine and
        // render backend stay in lockstep.
        if (layers.length === 0) {
            this.chassis.interrupt({
                "RenderSurfaceUpdate": {},
            }, undefined);
            return;
        }
        for (let layerId of layers) {
            this.chassis.interrupt({
                "RenderSurfaceUpdate": {
                    "layer_id": layerId,
                },
            }, undefined);
        }
    }


    private installPageScrollActivityListeners() {
        if (this.pageScrollActivityListenersInstalled) {
            return;
        }
        window.addEventListener("scroll", this.pageScrollActivityListener, { passive: true });
        window.addEventListener("wheel", this.pageScrollActivityListener, { passive: true });
        window.addEventListener("touchstart", this.pageScrollActivityListener, { passive: true });
        window.addEventListener("touchmove", this.pageScrollActivityListener, { passive: true });
        this.pageScrollActivityListenersInstalled = true;
    }

    private uninstallPageScrollActivityListeners() {
        if (!this.pageScrollActivityListenersInstalled) {
            return;
        }
        window.removeEventListener("scroll", this.pageScrollActivityListener);
        window.removeEventListener("wheel", this.pageScrollActivityListener);
        window.removeEventListener("touchstart", this.pageScrollActivityListener);
        window.removeEventListener("touchmove", this.pageScrollActivityListener);
        this.pageScrollActivityListenersInstalled = false;
    }

    private readPageScrollPosition() {
        // Use the same document origin as client-coordinate input and DOM rectangles.
        return {
            scrollX: window.scrollX ?? document.scrollingElement?.scrollLeft ?? 0,
            scrollY: window.scrollY ?? document.scrollingElement?.scrollTop ?? 0,
        };
    }

    private readVisiblePageViewport(pageScroll: {scrollX: number; scrollY: number}) {
        const root = document.documentElement;
        const visualViewport = window.visualViewport;
        if (visualViewport != null) {
            return {
                width: visualViewport.width,
                height: visualViewport.height,
                // WebKit can move its reported offset independently of the document.
                // Anchor the visible tile window to the visual viewport's page position.
                offsetX: Number.isFinite(visualViewport.pageLeft)
                    ? visualViewport.pageLeft - pageScroll.scrollX : visualViewport.offsetLeft,
                offsetY: Number.isFinite(visualViewport.pageTop)
                    ? visualViewport.pageTop - pageScroll.scrollY : visualViewport.offsetTop,
            };
        }
        return {
            width: root.clientWidth || window.innerWidth || this.mount?.clientWidth || 0,
            height: window.innerHeight ?? root.clientHeight ?? this.mount?.clientHeight ?? 0,
            offsetX: 0,
            offsetY: 0,
        };
    }

    private syncDelegatedPageScrollViewport(publish = true) {
        if (this.activePageScrollScrollerId == null) {
            return;
        }
        let leaf = this.nodesLookup.get(this.activePageScrollScrollerId);
        let canvasHost = leaf != null ? this.getScrollerCanvasHost(leaf) : null;
        if (leaf == null || canvasHost == null) {
            return;
        }
        // Root page-scroll delegation keeps layout pinned to the layout viewport, but the visible
        // tile window on iOS Safari still follows the browser's visual viewport as toolbars move.
        // Feed that live visible viewport into the tiled root surface host without relaying it
        // through engine viewport updates, which would relayout the scene mid-gesture.
        const pageScroll = this.readPageScrollPosition();
        const visibleViewport = this.readVisiblePageViewport(pageScroll);
        let approvedScrollX = pageScroll.scrollX;
        let approvedScrollY = pageScroll.scrollY;
        if (this.presentedPageScrollY !== approvedScrollY) {
            this.presentedPageScrollY = approvedScrollY;
            this.layers.updatePageMaskViewport(this.activePageScrollScrollerId, approvedScrollY);
            const y = `${approvedScrollY}px`;
            leaf.style.setProperty('--pax-page-y', y);
            this.mount?.style.setProperty('--pax-page-y', y);
        }

        // Startup waits for a frame with no new layout feedback. Sampling the
        // same visual viewport is not a resize. Observation-only passes must
        // not consume a change before the next application frame publishes it.
        const last = this.publishedPageViewport;
        if (publish && this.chassis && (!last || last.width !== visibleViewport.width
            || last.height !== visibleViewport.height || last.offsetX !== visibleViewport.offsetX
            || last.offsetY !== visibleViewport.offsetY || last.scrollX !== pageScroll.scrollX
            || last.scrollY !== pageScroll.scrollY)) {
            this.publishedPageViewport = {...visibleViewport, ...pageScroll};
            this.chassis.interrupt({
                "VisualViewportUpdate": {
                    "width": visibleViewport.width,
                    "height": visibleViewport.height,
                    "offset_x": visibleViewport.offsetX,
                    "offset_y": visibleViewport.offsetY,
                    "page_scroll_x": pageScroll.scrollX,
                    "page_scroll_y": pageScroll.scrollY,
                },
            }, undefined);
        }

        if (this.mount) writePageViewport(this.mount, visibleViewport.width, visibleViewport.height, approvedScrollX, approvedScrollY);
        writePageViewport(canvasHost, visibleViewport.width, visibleViewport.height, approvedScrollX, approvedScrollY);
    }

    private setPageScrollPosition(nextScrollX?: number, nextScrollY?: number) {
        let current = this.readPageScrollPosition();
        let targetX = nextScrollX ?? current.scrollX;
        let targetY = nextScrollY ?? current.scrollY;
        window.scrollTo(targetX, targetY);
    }

    private pageScrollActivationPosition(approvedScrollX: number, approvedScrollY: number, state: ScrollerMeasurementState) {
        let current = this.readPageScrollPosition();
        // An initial zero allows history restoration. Once an axis has moved,
        // a native return to zero is a position that must survive the handoff.
        return {
            scrollX: state.scrollRevisionX != null || Math.abs(approvedScrollX) > 0.5 ? approvedScrollX : current.scrollX,
            scrollY: state.scrollRevisionY != null || Math.abs(approvedScrollY) > 0.5 ? approvedScrollY : current.scrollY,
        };
    }

    private setDocumentPageScrollMode(
        active: boolean,
        viewportWidth?: number,
        viewportHeight?: number,
        contentHeight?: number,
        scrollX?: number,
        scrollY?: number,
    ) {
        if (!this.allowPageScroll) return;
        let root = document.documentElement;
        if (active) {
            root.style.overflow = "auto";
            root.style.height = "auto";
            document.body.style.overflow = "visible";
            document.body.style.height = "auto";
            if (this.mount != null) {
                this.mount.style.overflow = "visible";
                this.mount.style.height = `${Math.max(contentHeight ?? 0, viewportHeight ?? 0)}px`;
                writePageViewport(this.mount, viewportWidth ?? 0, viewportHeight ?? 0, scrollX ?? 0, scrollY ?? 0);
            }
        } else {
            root.style.overflow = "";
            root.style.height = "";
            document.body.style.overflow = "";
            document.body.style.height = "";
            if (this.mount != null) {
                this.mount.style.overflow = "";
                this.mount.style.height = "";
                delete this.mount.dataset.viewportWidth;
                delete this.mount.dataset.viewportHeight;
                delete this.mount.dataset.approvedScrollX;
                delete this.mount.dataset.approvedScrollY;
            }
        }
        this.layers.setRootPageScrollMode(active);
        if (!active) {
            this.clearPageSnap();
            this.publishedPageViewport = undefined;
            this.presentedPageScrollY = undefined;
            this.mount?.style.removeProperty('--pax-page-y');
        }
    }

    private setLeafPageScrollMode(scrollerId: number, leaf: HTMLElement, active: boolean) {
        if (active) {
            if (leaf.dataset.pageScrollDelegated === "true") return;
            leaf.dataset.pageScrollDelegated = "true";
            leaf.style.overflowX = "visible";
            leaf.style.overflowY = "visible";
            // Root page-scroll delegation needs the browser to account for overflow outside the
            // viewport-sized scroller host, so we intentionally relax paint containment here.
            leaf.style.contain = "layout style";
            leaf.style.willChange = "auto";
        } else if (leaf.dataset.pageScrollDelegated === "true") {
            this.layers.updatePageMaskViewport(scrollerId, undefined);
            delete leaf.dataset.pageScrollDelegated;
            leaf.style.removeProperty('--pax-page-y');
            leaf.style.removeProperty('--pax-page-height');
            leaf.style.contain = "";
            leaf.style.willChange = "";
        }
    }

    private setPageScrollDelegation(
        scrollerId: number,
        leaf: HTMLElement,
        state: ScrollerMeasurementState,
        active: boolean,
        viewportWidth: number,
        viewportHeight: number,
        contentHeight: number,
        approvedScrollX: number,
        approvedScrollY: number,
    ) {
        if (active) leaf.style.setProperty('--pax-page-height', `${Math.max(viewportHeight, contentHeight)}px`);
        if (state.delegatesToPageScroll === active && this.activePageScrollScrollerId === (active ? scrollerId : undefined)) {
            this.setLeafPageScrollMode(scrollerId, leaf, active);
            if (active) {
                this.setDocumentPageScrollMode(
                    true,
                    viewportWidth,
                    viewportHeight,
                    contentHeight,
                    approvedScrollX,
                    approvedScrollY,
                );
            }
            return;
        }

        if (!active && this.activePageScrollScrollerId === scrollerId) {
            window.scrollTo(0, 0);
        }

        if (active) {
            if (this.activePageScrollScrollerId != null && this.activePageScrollScrollerId !== scrollerId) {
                let previousLeaf = this.nodesLookup.get(this.activePageScrollScrollerId);
                let previousState = this.scrollerMeasurementStates.get(this.activePageScrollScrollerId);
                if (previousLeaf != null && previousState != null) {
                    previousState.delegatesToPageScroll = false;
                    this.setLeafPageScrollMode(this.activePageScrollScrollerId, previousLeaf, false);
                }
            }
            let activationScroll = this.pageScrollActivationPosition(approvedScrollX, approvedScrollY, state);
            this.publishedPageViewport = undefined;
            this.presentedPageScrollY = undefined;
            this.activePageScrollScrollerId = scrollerId;
            this.installPageScrollActivityListeners();
            this.setDocumentPageScrollMode(
                true,
                viewportWidth,
                viewportHeight,
                contentHeight,
                activationScroll.scrollX,
                activationScroll.scrollY,
            );
            this.setPageScrollPosition(activationScroll.scrollX, activationScroll.scrollY);
            this.syncDelegatedPageScrollViewport();
            this.emitScrollerPosition(
                scrollerId,
                {
                    scrollX: activationScroll.scrollX,
                    scrollY: activationScroll.scrollY,
                    presentationScrollX: activationScroll.scrollX,
                    presentationScrollY: activationScroll.scrollY,
                },
                state,
            );
        } else if (this.activePageScrollScrollerId === scrollerId) {
            this.activePageScrollScrollerId = undefined;
            this.uninstallPageScrollActivityListeners();
            this.setDocumentPageScrollMode(false);
            this.publishedPageViewport = undefined;
            this.chassis?.interrupt({VisualViewportDetached: {}}, undefined);
        }

        state.delegatesToPageScroll = active;
        this.setLeafPageScrollMode(scrollerId, leaf, active);
        this.activateScrollerMeasurement(scrollerId);
    }

    private syncScrollerSnap(
        patch: { snapPointsX?: number[] | null; snapPointsY?: number[] | null },
        state: ScrollerMeasurementState,
        leaf: HTMLElement,
        snapHost: HTMLElement,
        delegateToPageScroll: boolean,
    ) {
        let scrollerId = Number.parseInt(leaf.getAttribute("pax_id") ?? "", 10);
        if (!Number.isFinite(scrollerId)) {
            scrollerId = -1;
        }
        let snapPointsChanged = false;
        if (patch.snapPointsX != null) {
            state.snapPointsX = [...patch.snapPointsX];
            snapPointsChanged = true;
        }
        if (patch.snapPointsY != null) {
            state.snapPointsY = [...patch.snapPointsY];
            snapPointsChanged = true;
        }
        let snapHostChanged = state.snapHostDelegatesToPageScroll !== delegateToPageScroll;
        state.snapHostDelegatesToPageScroll = delegateToPageScroll;
        let snapPointsX = state.snapPointsX ?? [];
        let snapPointsY = state.snapPointsY ?? [];
        let hasX = snapPointsX.length > 0;
        let hasY = snapPointsY.length > 0;
        let snapType = "none";
        if (hasX && hasY) {
            snapType = "both mandatory";
        } else if (hasY) {
            snapType = "y mandatory";
        } else if (hasX) {
            snapType = "x mandatory";
        }

        let targetHost = snapHost;
        if (delegateToPageScroll) {
            this.applyScrollSnapType(leaf, "none");
            this.applyPageScrollSnapType(snapType);
            let pageHost = this.ensurePageSnapHost();
            if (pageHost != null) {
                targetHost = pageHost;
            }
            if (scrollerId >= 0) {
                this.pageSnapOwnerScrollerId = scrollerId;
            }
        } else {
            this.applyScrollSnapType(leaf, snapType);
            // A nested Scroller's own snap settings are independent of the page.
            if (this.pageSnapOwnerScrollerId === scrollerId) this.clearPageSnap();
        }
        if (snapHostChanged && targetHost !== snapHost) {
            this.renderSnapMarkers(snapHost, [], []);
        }
        if (snapPointsChanged || snapHostChanged) {
            this.renderSnapMarkers(targetHost, snapPointsX, snapPointsY);
        }
    }

    private applyScrollSnapType(target: HTMLElement, snapType: string) {
        if (snapType === "none") {
            target.style.scrollSnapType = "";
            target.style.scrollSnapStop = "";
            return;
        }
        target.style.scrollSnapType = snapType;
        target.style.scrollSnapStop = "always";
    }

    private clearPageSnap() {
        if (this.pageSnapOwnerScrollerId == null) return;
        this.applyPageScrollSnapType("none");
        this.pageSnapHost?.replaceChildren();
        this.pageSnapOwnerScrollerId = undefined;
    }

    private applyPageScrollSnapType(snapType: string) {
        if (!this.allowPageScroll) return;
        let root = document.documentElement;
        let body = document.body;
        if (snapType === "none") {
            root.style.scrollSnapType = "";
            root.style.scrollSnapStop = "";
            body.style.scrollSnapType = "";
            body.style.scrollSnapStop = "";
            return;
        }
        root.style.scrollSnapType = snapType;
        root.style.scrollSnapStop = "always";
        body.style.scrollSnapType = snapType;
        body.style.scrollSnapStop = "always";
    }

    private renderSnapMarkers(
        snapHost: HTMLElement,
        snapPointsX: number[],
        snapPointsY: number[],
    ) {
        while (snapHost.firstChild) {
            snapHost.removeChild(snapHost.firstChild);
        }
        let hasX = snapPointsX.length > 0;
        let hasY = snapPointsY.length > 0;
        if (!hasX && !hasY) {
            return;
        }

        let pointsX = hasX ? snapPointsX : [0];
        let pointsY = hasY ? snapPointsY : [0];
        // CSS scroll snapping needs actual child boxes at each snap coordinate.
        // The 1px markers are inert layout anchors for those browser snap targets.
        for (let x of pointsX) {
            for (let y of pointsY) {
                let marker = document.createElement("div");
                marker.dataset.role = "scroller-snap-point";
                marker.style.position = "absolute";
                marker.style.width = "1px";
                marker.style.height = "1px";
                marker.style.left = `${x}px`;
                marker.style.top = `${y}px`;
                marker.style.pointerEvents = "none";
                marker.style.scrollSnapAlign = "start";
                snapHost.appendChild(marker);
            }
        }
    }

    private shouldDelegateToPageScroll(
        leaf: HTMLElement,
        patch: ScrollerUpdate,
        state: ScrollerMeasurementState,
    ) {
        if (!this.allowPageScroll || !state.isRootScroller) {
            return false;
        }
        if ((patch.contentLayerId ?? state.contentLayerId) == null || !(patch.clipContent ?? state.clipContent)) {
            return false;
        }
        // The document has a rectangular viewport and an unshifted scroll origin.
        // Preserve element clipping and local coordinates for other scroll surfaces.
        if ((patch.borderRadius ?? state.borderRadius ?? 0) > 0
            || (patch.contentOriginX ?? state.contentOriginX ?? 0) !== 0
            || (patch.contentOriginY ?? state.contentOriginY ?? 0) !== 0) {
            return false;
        }
        let transform = patch.transform ?? state.transform;
        if (!isViewportAnchoredTransform(transform)
            || !isViewportPlane(patch.presentationProjection ?? state.presentationProjection)) {
            return false;
        }
        let viewportWidth = patch.sizeX ?? state.viewportWidth;
        let viewportHeight = patch.sizeY ?? state.viewportHeight;
        let contentWidth = patch.sizeInnerPaneX ?? state.contentWidth;
        let contentHeight = patch.sizeInnerPaneY ?? state.contentHeight;
        if (
            viewportWidth == null
            || viewportHeight == null
            || contentWidth == null
            || contentHeight == null
        ) {
            return false;
        }
        // Compare each patch with the layout it was produced for. A classic
        // scrollbar can narrow the document before the next ResizeObserver.
        const layout = this.layoutViewport;
        const targetWidth = state.delegatesToPageScroll && layout ? layout.width
            : document.documentElement.clientWidth || window.innerWidth || this.mount?.clientWidth || 0;
        const limit = state.pageWidthLimit;
        if (limit && window.innerWidth === limit.windowWidth
            && (limit.fixedViewport ? viewportWidth : contentWidth) > limit.clientWidth + 0.5) {
            // Releasing the page restores the gutter's width. Don't immediately
            // acquire it again for the same oversized pane and oscillate forever.
            return false;
        }
        state.pageWidthLimit = undefined;
        const fixedViewport = viewportWidth > targetWidth && !nearlyEqual(viewportWidth, targetWidth);
        if (contentWidth > viewportWidth + 0.5 || fixedViewport) {
            if (state.delegatesToPageScroll && targetWidth < window.innerWidth) {
                state.pageWidthLimit = {windowWidth: window.innerWidth, clientWidth: targetWidth, fixedViewport};
            }
            return false;
        }
        if (contentHeight <= viewportHeight + 0.5) {
            // No vertical scroll area to delegate.
            return false;
        }
        // The engine intentionally retains its layout height during a toolbar-only
        // resize. Comparing its root Scroller to the live innerHeight here would
        // disqualify the current owner mid-swipe and reset the document to zero.
        // Initial acquisition still requires the Scroller to fill the window.
        const targetHeight = state.delegatesToPageScroll && layout && isIOSWebKitBrowser()
            ? layout.height : window.innerHeight ?? document.documentElement.clientHeight ?? this.mount?.clientHeight ?? 0;
        return nearlyEqual(viewportWidth, targetWidth) && nearlyEqual(viewportHeight, targetHeight);
    }

    private emitScrollerPosition(
        id: number,
        measurement: ScrollerMeasurement,
        state?: ScrollerMeasurementState,
    ) {
        // Page-scroll delegation can also emit synchronously during configuration.
        if (state?.awaitingInitialConfiguration) return;
        const unchangedX = state != null && !state.acknowledgeScrollX
            && Math.abs(state.lastSentScrollX - measurement.scrollX) <= 0.1
            && Math.abs(state.lastSentPresentationScrollX - measurement.presentationScrollX) <= 0.1;
        const unchangedY = state != null && !state.acknowledgeScrollY
            && Math.abs(state.lastSentScrollY - measurement.scrollY) <= 0.1
            && Math.abs(state.lastSentPresentationScrollY - measurement.presentationScrollY) <= 0.1;
        const motion = state?.autoScrollX;
        const ownershipChanged = motion && motion.userScrolling !== motion.lastSentUserScrolling;
        if (unchangedX && unchangedY && !ownershipChanged) return;
        if (motion) motion.lastSentUserScrolling = motion.userScrolling;
        if (state && !unchangedX) {
            state.acknowledgeScrollX = false;
            state.lastSentScrollX = measurement.scrollX;
            state.lastSentPresentationScrollX = measurement.presentationScrollX;
        }
        if (state && !unchangedY) {
            state.acknowledgeScrollY = false;
            state.lastSentScrollY = measurement.scrollY;
            state.lastSentPresentationScrollY = measurement.presentationScrollY;
        }
        let message = {
            "ScrollerPosition": {
                "id": id,
                "scroll_x": measurement.scrollX,
                "scroll_y": measurement.scrollY,
                "presentation_scroll_x": measurement.presentationScrollX,
                "presentation_scroll_y": measurement.presentationScrollY,
                // The coordinates describe the displayed position. Only a
                // stamped axis may update an application binding before its tick.
                "scroll_revision_x": unchangedX ? undefined : (state?.scrollRevisionX ?? 0),
                "scroll_revision_y": unchangedY ? undefined : (state?.scrollRevisionY ?? 0),
                "user_scrolling_x": motion?.userScrolling,
            }
        };
        this.chassis!.interrupt(message, undefined);
    }

    private activateScrollerMeasurement(id: number) {
        let state = this.scrollerMeasurementStates.get(id);
        if (state == null) {
            return;
        }
        state.active = true;
        state.stableFrames = 0;
    }

    // Move already painted content on browser refreshes, including those spent
    // finishing a Pax frame. Feed offsets back through ordinary native sampling.
    advanceAutoScroll(now: number) {
        for (const [id, state] of this.scrollerMeasurementStates) {
            const motion = state.autoScrollX;
            if (!motion) continue;
            const leaf = this.nodesLookup.get(id);
            if (!leaf) continue;
            const enabled = !state.delegatesToPageScroll && !state.snapPointsX?.length && !document.hidden;
            if (motion.advance(leaf, now, enabled)) {
                this.activateScrollerMeasurement(id);
            }
        }
    }

    private observeHostScroll(id: number) {
        const state = this.scrollerMeasurementStates.get(id);
        const leaf = this.nodesLookup.get(id);
        if (state && leaf && !state.awaitingInitialConfiguration)
            this.recordNativeScroll(state, this.measureScrollerPosition(leaf, state));
    }

    private recordNativeScroll(state: ScrollerMeasurementState, position: ScrollerMeasurement) {
        const movedX = position.scrollX !== (state.nativeScrollX ?? state.lastMeasuredScrollX);
        const movedY = position.scrollY !== (state.nativeScrollY ?? state.lastMeasuredScrollY);
        if (movedX) {
            state.autoScrollX?.observe(position.scrollX);
            state.scrollRevisionX = ((state.scrollRevisionX ?? 0) + 1) >>> 0;
            state.acknowledgeScrollX = true;
        }
        if (movedY) {
            state.scrollRevisionY = ((state.scrollRevisionY ?? 0) + 1) >>> 0;
            state.acknowledgeScrollY = true;
        }
        state.nativeScrollX = position.scrollX;
        state.nativeScrollY = position.scrollY;
        if (movedX || movedY) {
            // A reversal can return to the last sent coordinate before the next
            // foreground sample. Rust still needs its new basis for future commands.
            state.active = true;
            state.stableFrames = 0;
        }
    }

    private queueScrollerUpdate(patch: ScrollerUpdate) {
        if (patch.id == null) {
            return;
        }
        let queued = this.pendingScrollerUpdates.get(patch.id) ?? { id: patch.id };
        if (patch.parentFrame !== undefined) queued.parentFrame = patch.parentFrame;
        if (patch.zIndex != null) queued.zIndex = patch.zIndex;
        if (patch.autoScrollVelocityX != null) queued.autoScrollVelocityX = patch.autoScrollVelocityX;
        if (patch.sizeX != null) {
            queued.sizeX = patch.sizeX;
        }
        if (patch.sizeY != null) {
            queued.sizeY = patch.sizeY;
        }
        if (patch.clipContent != null) {
            queued.clipContent = patch.clipContent;
        }
        if (patch.borderRadius != null) {
            queued.borderRadius = patch.borderRadius;
        }
        if (patch.sizeInnerPaneX != null) {
            queued.sizeInnerPaneX = patch.sizeInnerPaneX;
        }
        if (patch.sizeInnerPaneY != null) {
            queued.sizeInnerPaneY = patch.sizeInnerPaneY;
        }
        if (patch.snapPointsX != null) {
            queued.snapPointsX = [...patch.snapPointsX];
        }
        if (patch.snapPointsY != null) {
            queued.snapPointsY = [...patch.snapPointsY];
        }
        if (patch.transform != null) {
            queued.transform = [...patch.transform];
        }
        if (patch.opacity != null) {
            queued.opacity = patch.opacity;
        }
        if (patch.scrollX != null) {
            queued.scrollX = patch.scrollX;
        }
        if (patch.scrollY != null) {
            queued.scrollY = patch.scrollY;
        }
        if (patch.contentOriginX != null) queued.contentOriginX = patch.contentOriginX;
        if (patch.contentOriginY != null) queued.contentOriginY = patch.contentOriginY;
        if (patch.presentationScrollX != null) {
            queued.presentationScrollX = patch.presentationScrollX;
        }
        if (patch.presentationScrollY != null) {
            queued.presentationScrollY = patch.presentationScrollY;
        }
        if (patch.scrollX != null || patch.presentationScrollX != null) queued.scrollRevisionX = patch.scrollRevisionX;
        if (patch.scrollY != null || patch.presentationScrollY != null) queued.scrollRevisionY = patch.scrollRevisionY;
        if (patch.contentLayerId != null) {
            queued.contentLayerId = patch.contentLayerId;
        }
        if (patch.presentationProjection != null) queued.presentationProjection = [...patch.presentationProjection];
        if (patch.presentedBounds != null) {
            queued.presentedBounds = [...patch.presentedBounds];
        }
        if (patch.presentedClipBounds != null) {
            queued.presentedClipBounds = [...patch.presentedClipBounds];
        }
        this.pendingScrollerUpdates.set(patch.id, queued);
    }

    private replayPendingScrollerUpdate(id: number) {
        let queued = this.pendingScrollerUpdates.get(id);
        if (queued == null) {
            return;
        }
        this.pendingScrollerUpdates.delete(id);
        this.scrollerUpdate(queued);
    }

    displayedScrollOffsets(): [number, number, number][] {
        const offsets: [number, number, number][] = [];
        for (const [id, state] of this.scrollerMeasurementStates) {
            const leaf = this.nodesLookup.get(id);
            if (!leaf) continue;
            const position = this.measureScrollerPosition(leaf, state);
            offsets.push([id, position.presentationScrollX, position.presentationScrollY]);
        }
        return offsets;
    }

    private measureScrollerPosition(
        leaf: HTMLElement,
        state: ScrollerMeasurementState,
    ): ScrollerMeasurement {
        if (state.delegatesToPageScroll) {
            let pageScroll = this.readPageScrollPosition();
            return {
                scrollX: pageScroll.scrollX,
                scrollY: pageScroll.scrollY,
                presentationScrollX: pageScroll.scrollX,
                presentationScrollY: pageScroll.scrollY,
            };
        }
        let scrollX = leaf.scrollLeft;
        let scrollY = leaf.scrollTop;
        let presentationScrollX = scrollX + (state.contentOriginX ?? 0);
        let presentationScrollY = scrollY + (state.contentOriginY ?? 0);
        return {
            scrollX,
            scrollY,
            presentationScrollX,
            presentationScrollY,
        };
    }

    scrollerCreate(patch: AnyCreatePatch){
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);

        let scrollerDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        let innerPane: HTMLDivElement = this.objectManager.getFromPool(DIV);
        let snapHost: HTMLDivElement = this.objectManager.getFromPool(DIV);
        let canvasHost: HTMLDivElement = this.objectManager.getFromPool(DIV);
        let contentHost: HTMLDivElement = this.objectManager.getFromPool(DIV);
        let scrollerId = patch.id!;
        let vectorIslandEnabled = browserOwnedVectorScrollerIslandsEnabled();
        innerPane.setAttribute("class", INNER_PANE);
        scrollerDiv.style.background = "transparent";
        scrollerDiv.style.backgroundColor = "transparent";
        innerPane.style.background = "transparent";
        innerPane.style.backgroundColor = "transparent";
        snapHost.dataset.role = "scroller-snap-host";
        snapHost.style.position = "absolute";
        snapHost.style.top = "0";
        snapHost.style.left = "0";
        snapHost.style.width = "100%";
        snapHost.style.height = "100%";
        snapHost.style.pointerEvents = "none";
        snapHost.style.zIndex = "0";
        snapHost.style.background = "transparent";
        snapHost.style.backgroundColor = "transparent";
        canvasHost.dataset.role = "scroller-canvas-host";
        canvasHost.dataset.scrollerId = String(scrollerId);
        canvasHost.style.position = "absolute";
        canvasHost.style.top = "0";
        canvasHost.style.left = "0";
        canvasHost.style.width = "100%";
        canvasHost.style.height = "100%";
        canvasHost.style.pointerEvents = "none";
        canvasHost.style.overflow = "visible";
        canvasHost.style.zIndex = "0";
        canvasHost.style.background = "transparent";
        canvasHost.style.backgroundColor = "transparent";
        canvasHost.dataset.viewportWidth = "0";
        canvasHost.dataset.viewportHeight = "0";
        canvasHost.dataset.approvedScrollX = "0";
        canvasHost.dataset.approvedScrollY = "0";
        canvasHost.dataset.warmState = patch.parentFrame == null ? "warm" : "cold";
        canvasHost.dataset.renderState = "active";
        contentHost.dataset.role = "scroller-content-host";
        contentHost.dataset.scrollerId = String(scrollerId);
        contentHost.dataset.renderState = "active";
        contentHost.style.position = "absolute";
        contentHost.style.top = "0";
        contentHost.style.left = "0";
        contentHost.style.width = "100%";
        contentHost.style.height = "100%";
        contentHost.style.transformOrigin = "top left";
        contentHost.style.pointerEvents = "none";
        contentHost.style.background = "transparent";
        contentHost.style.backgroundColor = "transparent";
        // Keep the native overlay host above the canvas host inside browser-owned scroller
        // islands. Individual layer canvases/native elements can still order locally within those
        // hosts, but the hosts themselves should never invert.
        contentHost.style.zIndex = "1";
        let scheduleMeasurement = (event: Event) => {
            this.activateScrollerMeasurement(scrollerId);
            if (event.type === "scroll") this.observeHostScroll(scrollerId);
            else {
                this.scrollerMeasurementStates.get(scrollerId)?.autoScrollX?.input(event);
            }
        };
        scrollerDiv.addEventListener("scroll", scheduleMeasurement, { passive: true });
        scrollerDiv.addEventListener("wheel", scheduleMeasurement, { passive: true });
        scrollerDiv.addEventListener("touchmove", scheduleMeasurement, { passive: true });
        scrollerDiv.addEventListener("touchstart", scheduleMeasurement, { passive: true });
        scrollerDiv.addEventListener("touchend", scheduleMeasurement, { passive: true });
        scrollerDiv.addEventListener("touchcancel", scheduleMeasurement, { passive: true });

        innerPane.appendChild(snapHost);
        innerPane.appendChild(canvasHost);
        innerPane.appendChild(contentHost);
        scrollerDiv.appendChild(innerPane);
        scrollerDiv.setAttribute("class", NATIVE_LEAF_CLASS + " " + SCROLLER_CONTAINER)
        scrollerDiv.setAttribute("pax_id", String(patch.id));
        // Blink can cull descendant browser-owned canvases inside a paint-contained scrolling leaf
        // even while the GPU surfaces continue rendering. Scrollers that host island
        // canvases still need layout containment, but relaxing paint containment keeps nested
        // vector layers composited correctly in Chrome.
        scrollerDiv.style.contain = "layout style";


        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(scrollerDiv, patch.parentFrame, patch.renderLayerId);
            this.layers.registerParentFrameHost(patch.id, contentHost);
            if (
                vectorIslandEnabled
                && this.layers.registerScrollerIslandHosts(patch.id, canvasHost, contentHost)
            ) {
                this.surfacePlanPending = true;
            }
            this.nodesLookup.set(patch.id!, scrollerDiv);
            this.scrollerHosts.set(patch.id, {
                id: patch.id,
                leaf: scrollerDiv,
                innerPane,
                snapHost,
                canvasHost,
                contentHost,
                parked: false,
                warmed: patch.parentFrame == null,
                vectorIslandEnabled,
            });
            this.scrollerMeasurementStates.set(patch.id, {
                awaitingInitialConfiguration: true,
                active: true,
                stableFrames: 0,
                isRootScroller: patch.parentFrame == null,
                delegatesToPageScroll: false,
                snapHostDelegatesToPageScroll: false,
                contentLayerId: undefined,
                transform: [1, 0, 0, 1, 0, 0],
                lastMeasuredScrollX: scrollerDiv.scrollLeft,
                lastMeasuredScrollY: scrollerDiv.scrollTop,
                lastMeasuredPresentationScrollX: scrollerDiv.scrollLeft,
                lastMeasuredPresentationScrollY: scrollerDiv.scrollTop,
                lastSentScrollX: Number.NaN,
                lastSentScrollY: Number.NaN,
                lastSentPresentationScrollX: Number.NaN,
                lastSentPresentationScrollY: Number.NaN,
                acknowledgeScrollX: false,
                acknowledgeScrollY: false,
                snapPointsX: undefined,
                snapPointsY: undefined,
            });
            this.replayPendingScrollerUpdate(patch.id);
        } else {
            throw new Error("undefined id or renderLayer");
        }
    }

    scrollerUpdate(patch: ScrollerUpdate){
        let leaf = this.nodesLookup.get(patch.id!);
        // Preserve updates that precede their native host's creation.
        if (leaf == undefined) {
            this.queueScrollerUpdate(patch);
            return;
        }
        const state = this.scrollerMeasurementStates.get(patch.id!);
        if (state?.awaitingInitialConfiguration) {
            this.queueScrollerUpdate(patch);
            const initial = this.pendingScrollerUpdates.get(patch.id!)!;
            // Presence, not positivity: an explicitly zero-sized pane is valid.
            // Copy queued values rather than retaining a pooled patch object.
            if (initial.sizeX == null || initial.sizeY == null
                || initial.sizeInnerPaneX == null || initial.sizeInnerPaneY == null
                || initial.scrollX == null || initial.scrollY == null) return;
            patch = initial;
        }
        // Omission retains the previous parent. An explicit null returns to the root.
        if (state && patch.autoScrollVelocityX != null) {
            // Changing the request (even to zero) must not release an active gesture.
            state.autoScrollX ??= new ScrollMotion(state.nativeScrollX ?? state.lastMeasuredScrollX);
            state.autoScrollX.request(patch.autoScrollVelocityX);
        }
        if (state && patch.parentFrame !== undefined) state.isRootScroller = patch.parentFrame == null;
        const delegateToPageScroll = state != null && this.shouldDelegateToPageScroll(leaf, patch, state);
        const switchingScrollOwner = state && !state.awaitingInitialConfiguration
            && !!state.delegatesToPageScroll !== delegateToPageScroll;
        const tagged = patch.scrollRevisionX != null || patch.scrollRevisionY != null;
        const changesRange = patch.sizeX != null || patch.sizeY != null || patch.sizeInnerPaneX != null
            || patch.sizeInnerPaneY != null || patch.snapPointsX != null || patch.snapPointsY != null
            || patch.clipContent != null || patch.contentLayerId != null;
        let pending = this.batchingScrollCommands ? this.batchScrollCommands.get(patch.id!) : undefined;
        let transferPosition: ScrollerMeasurement | undefined;
        if (state && (tagged || switchingScrollOwner || (this.batchingScrollCommands && changesRange))) {
            // Async scrolling may have advanced even before the next DOM scroll
            // event. Compare against input before this batch changes the pane;
            // a temporary range clamp during settlement is not another gesture.
            const position = pending?.beforeLayout ?? this.measureScrollerPosition(leaf, state);
            if (switchingScrollOwner) transferPosition = position;
            if (!pending?.beforeLayout) {
                if (!state.awaitingInitialConfiguration) this.recordNativeScroll(state, position);
                if (this.batchingScrollCommands) {
                    pending ??= {};
                    pending.beforeLayout = position;
                    this.batchScrollCommands.set(patch.id!, pending);
                }
            }
            const staleX = !state.awaitingInitialConfiguration && patch.scrollRevisionX != null && patch.scrollRevisionX !== (state.scrollRevisionX ?? 0);
            const staleY = !state.awaitingInitialConfiguration && patch.scrollRevisionY != null && patch.scrollRevisionY !== (state.scrollRevisionY ?? 0);
            if (staleX || staleY) {
                patch = {...patch};
                if (staleX) {
                    patch.scrollX = rebaseNativeScroll(pending?.x ?? position.scrollX, patch.scrollX, state.contentOriginX, patch.contentOriginX);
                    patch.presentationScrollX = undefined;
                }
                if (staleY) {
                    patch.scrollY = rebaseNativeScroll(pending?.y ?? position.scrollY, patch.scrollY, state.contentOriginY, patch.contentOriginY);
                    patch.presentationScrollY = undefined;
                }
            }
        }
        let scrollerInner = this.getScrollerInnerPane(leaf);
        let snapHost = this.getScrollerSnapHost(leaf);
        let canvasHost = this.getScrollerCanvasHost(leaf);
        let contentHost = this.getScrollerContentHost(leaf);
        if (scrollerInner == null || snapHost == null || canvasHost == null || contentHost == null) {
            return;
        }
        if (patch.presentationProjection != null) {
            const state = this.scrollerMeasurementStates.get(patch.id!);
            if (state) state.presentationProjection = patch.presentationProjection.length === 16 ? [...patch.presentationProjection] : undefined;
        }
        this.updatePresentationRecord(
            patch.id!,
            patch.presentedBounds,
            patch.presentedClipBounds,
        );
        this.applyLeafPlacement(leaf, patch);
        // Scrollers expose a dedicated descendant host via `registerParentFrameHost(...)` rather
        // than a layer-manager container record. Reparenting the scroller leaf is sufficient to
        // move that host with it; trying to route scroller placement through container-parent
        // updates trips the frame-only container API.

        // Handle size_x and size_y
        if (patch.sizeX != null) {
            leaf.style.width = patch.sizeX + "px";
        }
        if (patch.sizeY != null) {
            leaf.style.height = patch.sizeY + "px";
        }

        if (patch.sizeInnerPaneX != null) {
            scrollerInner.style.width = patch.sizeInnerPaneX + "px";
            canvasHost.style.width = patch.sizeInnerPaneX + "px";
            contentHost.style.width = patch.sizeInnerPaneX + "px";
            this.surfacePlanPending = true;
        }
        if (patch.sizeInnerPaneY != null) {
            scrollerInner.style.height = patch.sizeInnerPaneY + "px";
            canvasHost.style.height = patch.sizeInnerPaneY + "px";
            contentHost.style.height = patch.sizeInnerPaneY + "px";
            this.surfacePlanPending = true;
        }

        const shouldClip = patch.clipContent ?? state?.clipContent ?? true;
        if (state && (patch.contentOriginX != null || patch.contentOriginY != null)) {
            const previousX = state.contentOriginX ?? 0;
            const previousY = state.contentOriginY ?? 0;
            state.contentOriginX = patch.contentOriginX ?? state.contentOriginX ?? 0;
            state.contentOriginY = patch.contentOriginY ?? state.contentOriginY ?? 0;
            // This and the scroll command below execute in one synchronous patch.
            // Keep canvas tile geometry/leases untouched and translate native content
            // in the same local coordinate system, before its inverse world transform.
            canvasHost.dataset.contentOriginX = String(state.contentOriginX);
            canvasHost.dataset.contentOriginY = String(state.contentOriginY);
            if (previousX !== state.contentOriginX || previousY !== state.contentOriginY) {
                // `translate: 0px` still creates a stacking context. Leave ordinary
                // hosts unchanged, and remove this translation when returning to zero.
                const translation = state.contentOriginX === 0 && state.contentOriginY === 0
                    ? '' : `${-state.contentOriginX}px ${-state.contentOriginY}px`;
                canvasHost.style.translate = translation;
                contentHost.style.translate = translation;
                this.surfacePlanPending = true;
                this.activateScrollerMeasurement(patch.id!);
            }
        }
        // Only the authored pane defines scrollable overflow. The native overlay
        // below it cancels the leaf's world transform; under a downscale its box
        // becomes larger than the pane and must not extend the browser's range.
        // `clip` bounds that overflow without adding another scrolling element or
        // paint containment (which can suppress nested canvas presentation).
        scrollerInner.style.overflow = shouldClip ? "clip" : "visible";
        const viewportWidth = (patch.sizeX ?? parseFloat(leaf.style.width)) || 0;
        const viewportHeight = (patch.sizeY ?? parseFloat(leaf.style.height)) || 0;
        const contentWidth = (patch.sizeInnerPaneX ?? parseFloat(scrollerInner.style.width)) || 0;
        const contentHeight = (patch.sizeInnerPaneY ?? parseFloat(scrollerInner.style.height)) || 0;
        let hosts = this.scrollerHosts.get(patch.id!);
        canvasHost.dataset.viewportWidth = String(viewportWidth);
        canvasHost.dataset.viewportHeight = String(viewportHeight);
        if (state != null) {
            // Scroller patches are delta-shaped, so root page-scroll delegation needs to remember
            // the last engine-approved layout metrics instead of falling back to transient DOM
            // scroll widths/heights during the first autosize settle.
            if (patch.contentLayerId != null) {
                state.contentLayerId = patch.contentLayerId;
            }
            if (patch.sizeX != null) {
                state.viewportWidth = patch.sizeX;
            }
            if (patch.sizeY != null) {
                state.viewportHeight = patch.sizeY;
            }
            if (patch.sizeInnerPaneX != null) {
                state.contentWidth = patch.sizeInnerPaneX;
            }
            if (patch.sizeInnerPaneY != null) {
                state.contentHeight = patch.sizeInnerPaneY;
            }
            if (patch.clipContent != null) {
                state.clipContent = patch.clipContent;
            }
        }
        if (hosts?.vectorIslandEnabled && patch.contentLayerId != null) {
            let claimed = this.layers.claimLayerForScrollerIsland(patch.contentLayerId, patch.id!);
            if (claimed) {
                this.surfacePlanPending = true;
            }
        }
        // A live leaf gives its position to the document before changes to its
        // overflow can clamp it. An authored command in this batch takes precedence.
        const commandX = patch.scrollX ?? pending?.x;
        const commandY = patch.scrollY ?? pending?.y;
        let approvedScrollX = patch.presentationScrollX
            ?? (commandX != null ? commandX + (state?.contentOriginX ?? 0) : undefined)
            ?? transferPosition?.presentationScrollX
            ?? (state?.delegatesToPageScroll ? state.nativeScrollX : undefined)
            ?? (state?.lastMeasuredPresentationScrollX ?? leaf.scrollLeft);
        let approvedScrollY = patch.presentationScrollY
            ?? (commandY != null ? commandY + (state?.contentOriginY ?? 0) : undefined)
            ?? transferPosition?.presentationScrollY
            ?? (state?.delegatesToPageScroll ? state.nativeScrollY : undefined)
            ?? (state?.lastMeasuredPresentationScrollY ?? leaf.scrollTop);
        if (state != null) {
            this.setPageScrollDelegation(
                patch.id!,
                leaf,
                state,
                delegateToPageScroll,
                viewportWidth,
                viewportHeight,
                contentHeight,
                approvedScrollX,
                approvedScrollY,
            );
        }
        if (state != null) {
            this.syncScrollerSnap(patch, state, leaf, snapHost, delegateToPageScroll);
        }
        if (!delegateToPageScroll) {
            leaf.style.overflowX = shouldClip
                ? (contentWidth > viewportWidth ? "auto" : "hidden")
                : "visible";
            leaf.style.overflowY = shouldClip
                ? (contentHeight > viewportHeight ? "auto" : "hidden")
                : "visible";
        }
        if (patch.borderRadius != null) {
            leaf.style.borderRadius = `${patch.borderRadius}px`;
            if (state) state.borderRadius = patch.borderRadius;
        }

        // Snap/clamp can leave the browser at its last reported offset even when
        // the engine requests another position. The already-scheduled measurement
        // must acknowledge that request once, including when no scroll event fires.
        // Matching native echoes and presentation-only patches remain deduplicated.
        if (state && patch.scrollX != null && Math.abs(patch.scrollX - state.lastSentScrollX) > 0.1)
            state.acknowledgeScrollX = true;
        if (state && patch.scrollY != null && Math.abs(patch.scrollY - state.lastSentScrollY) > 0.1)
            state.acknowledgeScrollY = true;

        // A delegated leaf has overflow:visible. Its scroll box can accept
        // the document's last displayed position only after restoring overflow
        // and the batch's final dimensions. A pending authored offset wins.
        const releasedPage = !delegateToPageScroll ? transferPosition : undefined;
        if (patch.scrollX != null || patch.scrollY != null || releasedPage) {
            const x = patch.scrollX ?? pending?.x
                ?? (releasedPage && releasedPage.presentationScrollX - (state?.contentOriginX ?? 0));
            const y = patch.scrollY ?? pending?.y
                ?? (releasedPage && releasedPage.presentationScrollY - (state?.contentOriginY ?? 0));
            if (this.batchingScrollCommands) {
                // Patches are pooled and axis deltas can arrive independently.
                const axes = this.batchScrollCommands.get(patch.id!) ?? {};
                if (x != null) axes.x = x;
                if (y != null) axes.y = y;
                this.batchScrollCommands.set(patch.id!, axes);
            } else {
                this.writeScrollCommand(patch.id!, x, y);
            }
        }
        if (patch.scrollX != null) {
            // Only authored commands carry scrollX/Y. Native observations carry
            // presentationScrollX/Y without writing back into browser momentum.
            if (delegateToPageScroll && this.mount != null) {
                this.mount.dataset.approvedScrollX = String(approvedScrollX);
            }
            canvasHost.dataset.approvedScrollX = String(approvedScrollX);
            this.activateScrollerMeasurement(patch.id!);
        }
        if (patch.scrollY != null) {
            if (delegateToPageScroll && this.mount != null) {
                this.mount.dataset.approvedScrollY = String(approvedScrollY);
            }
            canvasHost.dataset.approvedScrollY = String(approvedScrollY);
            this.activateScrollerMeasurement(patch.id!);
        }
        if (patch.presentationScrollX != null && patch.scrollX == null) {
            canvasHost.dataset.approvedScrollX = String(approvedScrollX);
            if (delegateToPageScroll && this.mount != null) {
                this.mount.dataset.approvedScrollX = String(approvedScrollX);
            }
            this.activateScrollerMeasurement(patch.id!);
        }
        if (patch.presentationScrollY != null && patch.scrollY == null) {
            canvasHost.dataset.approvedScrollY = String(approvedScrollY);
            if (delegateToPageScroll && this.mount != null) {
                this.mount.dataset.approvedScrollY = String(approvedScrollY);
            }
            this.activateScrollerMeasurement(patch.id!);
        }
        // Handle transform
        if (patch.transform != null) {
            let state = this.scrollerMeasurementStates.get(patch.id!);
            if (state != null) {
                state.transform = [...patch.transform];
            }
            leaf.style.transform = nativeWorldTransform(patch.transform);
            setNativeSurface(contentHost, patch.transform);
            this.activateScrollerMeasurement(patch.id!);
        }
        if (patch.opacity != null) {
            setLeafLocalOpacity(leaf, patch.opacity);
        }
        if (state?.awaitingInitialConfiguration) {
            // Release only after sizing, overflow/delegation and both position
            // commands have been applied. The next sample may report clamping.
            state.awaitingInitialConfiguration = false;
            this.pendingScrollerUpdates.delete(patch.id!);
            this.activateScrollerMeasurement(patch.id!);
        }
    }

    // A remounted autosized pane can be viewport-sized in an early patch and
    // scrollable by the end of the same native batch. Commit offsets only after
    // its final sizing/placement, before yielding to browser input or paint.
    withScrollCommandBatch(apply: () => void) {
        if (this.batchingScrollCommands) return apply();
        this.batchingScrollCommands = true;
        try {
            apply();
            for (const [id, {x, y}] of this.batchScrollCommands) {
                if (x != null || y != null) this.writeScrollCommand(id, x, y);
            }
        } finally {
            this.batchScrollCommands.clear();
            this.batchingScrollCommands = false;
        }
    }

    private writeScrollCommand(id: number, x?: number, y?: number) {
        const leaf = this.nodesLookup.get(id);
        if (!leaf) return;
        const state = this.scrollerMeasurementStates.get(id);
        const delegated = !!state?.delegatesToPageScroll;
        const page = delegated ? this.readPageScrollPosition() : undefined;
        const fromX = x != null ? (page?.scrollX ?? leaf.scrollLeft) : 0;
        const fromY = y != null ? (page?.scrollY ?? leaf.scrollTop) : 0;
        const dx = x != null && Math.abs(fromX - x) > 0.5 ? x : undefined;
        const dy = y != null && Math.abs(fromY - y) > 0.5 ? y : undefined;
        if (dx == null && dy == null) return;
        if (dx != null) this.surfaceTrace?.record('scroll-command', {id, axis: 'x', from: fromX, to: dx, active: !!state?.active, delegated});
        if (dy != null) this.surfaceTrace?.record('scroll-command', {id, axis: 'y', from: fromY, to: dy, active: !!state?.active, delegated});
        if (delegated) this.setPageScrollPosition(dx, dy);
        else {
            if (dx != null) leaf.scrollLeft = dx;
            if (dy != null) leaf.scrollTop = dy;
        }
        // Record the browser-resolved result of our own command (including snap
        // or clamp) so it does not invalidate another command on the same basis.
        if (state) {
            const actualPage = delegated ? this.readPageScrollPosition() : undefined;
            if (dx != null) {
                state.nativeScrollX = actualPage?.scrollX ?? leaf.scrollLeft;
                state.autoScrollX?.seek(state.nativeScrollX);
            }
            if (dy != null) state.nativeScrollY = actualPage?.scrollY ?? leaf.scrollTop;
        }
    }

    scrollerDelete(id: number){
        if (this.batchingScrollCommands) this.batchScrollCommands.delete(id);
        let oldNode = this.nodesLookup.get(id);
        if (oldNode == undefined) {
            throw new Error("tried to delete non-existent scroller");
        }
        let state = this.scrollerMeasurementStates.get(id);
        if (state?.delegatesToPageScroll) {
            this.setPageScrollDelegation(id, oldNode, state, false, 0, 0, 0, 0, 0);
        }
        if (this.pageSnapOwnerScrollerId === id) this.clearPageSnap();
        this.scrollerMeasurementStates.delete(id);
        this.pendingScrollerUpdates.delete(id);
        this.presentationRecords.delete(id);
        let hosts = this.scrollerHosts.get(id);
        if (this.layers.unregisterScrollerIslandHosts(
            id,
            hosts?.canvasHost ?? this.getScrollerCanvasHost(oldNode) ?? undefined,
            hosts?.contentHost ?? this.getScrollerContentHost(oldNode) ?? undefined,
        )) {
            this.surfacePlanPending = true;
        }
        this.layers.unregisterParentFrameHost(id, hosts?.contentHost ?? this.getScrollerContentHost(oldNode) ?? undefined);
        hosts?.canvasHost.parentElement?.removeChild(hosts.canvasHost);
        hosts?.contentHost.parentElement?.removeChild(hosts.contentHost);
        hosts?.snapHost.parentElement?.removeChild(hosts.snapHost);
        this.scrollerHosts.delete(id);
        let parent = oldNode.parentElement!;
        parent.removeChild(oldNode);
        this.forgetNativeElement(id);
    }

    eventBlockerCreate(patch: AnyCreatePatch){
        console.assert(patch.id != null);
        console.assert(patch.renderLayerId != null);

        let eventBlockerDiv: HTMLDivElement = this.objectManager.getFromPool(DIV);
        // let eventBlocker: HTMLDivElement = this.objectManager.getFromPool(DIV);
        eventBlockerDiv.setAttribute("class", NATIVE_LEAF_CLASS)
        eventBlockerDiv.setAttribute("pax_id", String(patch.id));


        if(patch.id != undefined && patch.renderLayerId != undefined){
            this.layers.addElement(eventBlockerDiv, patch.parentFrame, patch.renderLayerId);
            this.nodesLookup.set(patch.id!, eventBlockerDiv);
        } else {
            throw new Error("undefined id or renderLayer");
        }


    }

    eventBlockerUpdate(patch: EventBlockerUpdatePatch){
        let leaf = this.nodesLookup.get(patch.id!);
        if (leaf == undefined) {
            throw new Error("tried to update non-existent event blocker");
        }
        this.applyLeafPlacement(leaf, patch);
        // Handle size_x and size_y
        if (patch.sizeX != null) {
            leaf.style.width = patch.sizeX + "px";
        }
        if (patch.sizeY != null) {
            leaf.style.height = patch.sizeY + "px";
        }
        // Handle transform
        if (patch.transform != null) {
            leaf.style.transform = nativeWorldTransform(patch.transform);
        }
        if (patch.opacity != null) {
            setLeafLocalOpacity(leaf, patch.opacity);
        }
        if (patch.background != null) {
            leaf.style.backgroundColor = toCssColor(patch.background);
        }
    }

    eventBlockerDelete(id: number){
        let oldNode = this.nodesLookup.get(id);
        if (oldNode == undefined) {
            throw new Error("tried to delete non-existent event blocker");
        }
        let parent = oldNode.parentElement!;
        parent.removeChild(oldNode);
        this.forgetNativeElement(id);
    }

    async screenshot(patch: ScreenshotPatch, chassis: PaxChassisWeb) {
        let canvas: HTMLCanvasElement | null = null;
        let ctx: CanvasRenderingContext2D | null = null;
        let responded = false;

        const sendScreenshot = () => {
            if (responded || !canvas || !ctx) {
                return;
            }

            const imageData = ctx.getImageData(0, 0, canvas.width, canvas.height);
            const pixels = new Uint8Array(imageData.data.buffer);

            const message = {
                "Screenshot": {
                    "Data": {
                        "id": patch.id!,
                        "path": "",
                        "width": canvas.width,
                        "height": canvas.height,
                    }
                }
            };

            chassis.interrupt(message, pixels);
            responded = true;
            if (document.hidden) {
                this.postAsyncInterruptFlush?.();
            }
        };

        try {
            const mount = this.layers.parent;
            if (!(mount instanceof HTMLElement)) {
                console.warn('Could not resolve screenshot mount');
                return;
            }

            const scale = patch.scale ?? 1;
            canvas = document.createElement('canvas');
            canvas.width = Math.max(1, Math.round(mount.clientWidth * scale));
            canvas.height = Math.max(1, Math.round(mount.clientHeight * scale));
            const usePresentedCanvases = patch.thumbnail || document.hidden;

            ctx = canvas.getContext('2d');
            if (!ctx) {
                console.warn('Could not get canvas context');
                return;
            }

            const displayedTiles = this.presentation?.displayedTileReferences();
            const canvasLayers = Array
                .from(mount.querySelectorAll(`canvas.${CANVAS_CLASS}`))
                .reduce<ScreenshotCanvasLayer[]>((acc, element, index) => {
                    if (!(element instanceof HTMLCanvasElement)) {
                        return acc;
                    }
                    const layerId = screenshotCanvasLayerId(element);
                    const scrollerOrder = screenshotScrollerOrder(element, mount);
                    if (layerId == null || !scrollerOrder) {
                        return acc;
                    }
                    const front = displayedTiles?.get(element);
                    acc.push({
                        get element() { return front?.element ?? element; },
                        hasSource: front?.hasSource ?? element.dataset.paxDisplayedTile === undefined,
                        canReadSource: front?.canReadSource ?? (() => element.dataset.paxDisplayedTile === undefined),
                        index,
                        key: screenshotCanvasTileKey(element),
                        layerId,
                        scrollerOrder,
                        zIndex: screenshotCanvasZIndex(element),
                    });
                    return acc;
                }, []);
            const useScrollerOrder = hasScreenshotScrollerOrder(canvasLayers);
            canvasLayers.sort((a, b) => compareScreenshotCanvasLayers(a, b, useScrollerOrder));

            const canvasLayerKeys = new Map<number, Set<string>>();
            const requestId = patch.id!;
            if (!usePresentedCanvases) {
                for (const { layerId, canReadSource } of canvasLayers) {
                    if (canReadSource() && !canvasLayerKeys.has(layerId)) canvasLayerKeys.set(layerId, new Set());
                }
                // Requests cover the entire layer. Drain replies from siblings
                // with pending revisions too, even though we cannot paint them.
                for (const { layerId, key, hasSource } of canvasLayers) {
                    if (hasSource) canvasLayerKeys.get(layerId)?.add(key);
                }
            }

            for (const layerId of canvasLayerKeys.keys()) {
                chassis.request_layer_screenshot(layerId, requestId);
            }

            const nextAnimationFrame = () => waitForDocumentFrame(
                document,
                HIDDEN_TAB_FRAME_FALLBACK_MS,
            );
            const waitForPaint = async (frames: number = 1) => {
                for (let frame = 0; frame < frames; frame += 1) {
                    await nextAnimationFrame();
                }
            };

            const layerCanvasCache = new Map<string, HTMLCanvasElement>();
            const canvasForSurfaceScreenshot = (
                layerId: number,
                screenshot: LayerSurfaceScreenshotData,
            ) => {
                const cacheKey = `${layerId}:${screenshot.key}:${screenshot.width}x${screenshot.height}`;
                const cached = layerCanvasCache.get(cacheKey);
                if (cached) {
                    return cached;
                }
                const layerCanvas = document.createElement('canvas');
                layerCanvas.width = screenshot.width;
                layerCanvas.height = screenshot.height;
                const layerContext = layerCanvas.getContext('2d');
                if (!layerContext) {
                    return null;
                }
                const imageData = new ImageData(
                    new Uint8ClampedArray(screenshot.data),
                    screenshot.width,
                    screenshot.height,
                );
                layerContext.putImageData(imageData, 0, 0);
                layerCanvasCache.set(cacheKey, layerCanvas);
                return layerCanvas;
            };

            const drawCanvasSourceForLayer = (
                layer: ScreenshotCanvasLayer,
                source: CanvasImageSource,
                sourcePixelWidth: number,
                sourcePixelHeight: number,
            ) => {
                if (!canvas || !ctx) {
                    return;
                }

                const destination = screenshotRectInMount(layer.element, mount);
                const clip = screenshotClipRectInMount(layer.element, mount);
                const visible = intersectScreenshotRects(destination, clip);
                if (
                    visible == null
                    || destination.right <= destination.left
                    || destination.bottom <= destination.top
                ) {
                    return;
                }

                const scaleX = canvas.width / Math.max(mount.clientWidth, 1);
                const scaleY = canvas.height / Math.max(mount.clientHeight, 1);
                const sourceX = ((visible.left - destination.left) / screenshotRectWidth(destination))
                    * sourcePixelWidth;
                const sourceY = ((visible.top - destination.top) / screenshotRectHeight(destination))
                    * sourcePixelHeight;
                const sourceWidth = (screenshotRectWidth(visible) / screenshotRectWidth(destination))
                    * sourcePixelWidth;
                const sourceHeight = (screenshotRectHeight(visible) / screenshotRectHeight(destination))
                    * sourcePixelHeight;

                ctx.save();
                applyScreenshotCanvasClips(ctx, layer.element, mount, scaleX, scaleY);
                ctx.drawImage(
                    source,
                    sourceX,
                    sourceY,
                    sourceWidth,
                    sourceHeight,
                    visible.left * scaleX,
                    visible.top * scaleY,
                    screenshotRectWidth(visible) * scaleX,
                    screenshotRectHeight(visible) * scaleY,
                );
                ctx.restore();
            };

            const drawLayerSurfaceScreenshot = (
                layer: ScreenshotCanvasLayer,
                screenshot: LayerSurfaceScreenshotData,
            ) => {
                const layerCanvas = canvasForSurfaceScreenshot(layer.layerId, screenshot);
                if (!layerCanvas) {
                    return;
                }
                drawCanvasSourceForLayer(layer, layerCanvas, screenshot.width, screenshot.height);
            };

            const drawLayerCanvasFallback = (layer: ScreenshotCanvasLayer) => {
                try {
                    drawCanvasSourceForLayer(
                        layer,
                        layer.element,
                        layer.element.width,
                        layer.element.height,
                    );
                } catch (err) {
                    console.warn(
                        `Could not draw Pax canvas fallback for layer ${layer.layerId} tile ${layer.key}`,
                        err,
                    );
                }
            };

            const waitForLayerSurfaceScreenshots = async (
                layerId: number,
                expectedKeys: Set<string>,
            ) => {
                const captures = new Map<string, LayerSurfaceScreenshotData>();
                for (let attempt = 0; attempt < 10; attempt += 1) {
                    const screenshots = normalizeLayerSurfaceScreenshots(
                        chassis.take_layer_surface_screenshots(layerId, requestId),
                    );
                    screenshots.forEach((screenshot) => {
                        captures.set(screenshot.key ?? "single", screenshot);
                    });
                    const complete = Array
                        .from(expectedKeys)
                        .every((key) => captures.has(key));
                    if (complete) {
                        return captures;
                    }
                    await nextAnimationFrame();
                }
                const missingKeys = Array
                    .from(expectedKeys)
                    .filter((key) => !captures.has(key));
                console.warn(
                    `Timed out waiting for Pax canvas screenshot for layer ${layerId}`
                    + (missingKeys.length > 0 ? ` tiles ${missingKeys.join(",")}` : ""),
                );
                return captures;
            };

            if (usePresentedCanvases) {
                // Use the last presented surfaces. Full-resolution readbacks can stall a live
                // preview for seconds, and background tabs may never service them.
                for (const layer of canvasLayers) {
                    drawLayerCanvasFallback(layer);
                }
            } else {
                await waitForRegisteredFonts();
                await waitForPaint(2);

                const surfaceScreenshots = new Map<string, LayerSurfaceScreenshotData>();
                for (const [layerId, expectedKeys] of canvasLayerKeys) {
                    const screenshots = await waitForLayerSurfaceScreenshots(layerId, expectedKeys);
                    screenshots.forEach((screenshot, key) => {
                        surfaceScreenshots.set(layerSurfaceScreenshotKey(layerId, key), screenshot);
                    });
                }

                for (const layer of canvasLayers) {
                    const screenshot = surfaceScreenshots.get(
                        layerSurfaceScreenshotKey(layer.layerId, layer.key),
                    );
                    // A recycled (slot, key) can now describe a different scroller.
                    if (screenshot === undefined || !layer.canReadSource()) {
                        drawLayerCanvasFallback(layer);
                        continue;
                    }
                    drawLayerSurfaceScreenshot(layer, screenshot);
                }
            }

            const hasNativeOverlayContent = Array
                .from(mount.querySelectorAll(`.${NATIVE_OVERLAY_CLASS}`))
                .some((element) => element.childElementCount > 0);

            if (hasNativeOverlayContent) {
                if (!usePresentedCanvases && !document.hidden) {
                    const overlayRoot = Array
                        .from(mount.children)
                        .find((element) => element instanceof HTMLElement && element.classList.contains(NATIVE_OVERLAY_CLASS));
                    const overlayCanvas = await captureTransparentNativeOverlay(
                        (overlayRoot ?? mount) as HTMLElement,
                        mount,
                        scale,
                        this.layers,
                    ).catch((err) => {
                        console.warn('Proceeding without native overlay capture', err);
                        return null;
                    });
                    if (overlayCanvas) {
                        ctx.drawImage(overlayCanvas, 0, 0, canvas.width, canvas.height);
                    }
                }
                // html2canvas can stall in background tabs; the control/text fallbacks keep `pax dev look`
                // responsive even when the inspected page is hidden.
                drawNativeControlFallbacks(ctx, mount, canvas.width, canvas.height);
                drawPlainTextNativeLeaves(ctx, mount, canvas.width, canvas.height);
            }

            sendScreenshot();
        } catch (err) {
            console.error('html2canvas error:', err);
            sendScreenshot();
        }
    }
    
    cancelMesh(request: number) {
        this.meshLoader?.cancel(request);
    }

    loadMesh(request: number, path: string) {
        return this.meshLoader?.load(request, path);
    }

    async imageLoad(patch: ImageLoadPatch, chassis: PaxChassisWeb) {
        if (this.chassis !== chassis) {
            return
        }
        await this.imageLoader?.request(patch.path ?? "", patch.id!);
    }

    navigate(patch: NavigationPatch, onRouteChange: () => void) {
        navigateBrowser(patch.url, patch.target, url => {
            onRouteChange();
            this.chassis?.interrupt({ "RouteChange": serializeRouteLocation(url) }, []);
        });
    }

    setCursor(patch: SetCursorPatch) {
        if (this.mount) this.mount.style.cursor = patch.cursor!;
    }
}

type ScreenshotScroller = {owner: HTMLElement; zIndex: number};

type ScreenshotCanvasLayer = {
    element: HTMLCanvasElement;
    hasSource: boolean;
    canReadSource: () => boolean;
    index: number;
    key: string;
    layerId: number;
    scrollerOrder: ScreenshotScroller[];
    zIndex: number;
};

type LayerSurfaceScreenshotData = {
    data: Uint8Array | number[];
    height: number;
    id: number;
    key: string;
    logical_height?: number;
    logical_width?: number;
    origin_x?: number;
    origin_y?: number;
    width: number;
};

type ScreenshotRect = {
    left: number;
    top: number;
    right: number;
    bottom: number;
};

function normalizeLayerSurfaceScreenshots(value: any): LayerSurfaceScreenshotData[] {
    if (Array.isArray(value)) {
        return value.filter(isLayerSurfaceScreenshotData);
    }
    if (isLayerSurfaceScreenshotData(value)) {
        return [value];
    }
    return [];
}

function isLayerSurfaceScreenshotData(value: any): value is LayerSurfaceScreenshotData {
    return value != null
        && typeof value === "object"
        && value.data != null
        && Number.isFinite(value.width)
        && Number.isFinite(value.height);
}

function layerSurfaceScreenshotKey(layerId: number, key: string) {
    return `${layerId}:${key}`;
}

function screenshotCanvasLayerId(canvas: HTMLCanvasElement): number | undefined {
    const fromDataset = Number.parseInt(canvas.dataset.layerId ?? "", 10);
    if (Number.isFinite(fromDataset)) {
        return fromDataset;
    }
    const fromId = Number.parseInt(canvas.id, 10);
    return Number.isFinite(fromId) ? fromId : undefined;
}

function screenshotCanvasTileKey(canvas: HTMLCanvasElement) {
    return canvas.dataset.tileKey ?? "single";
}

function screenshotCanvasZIndex(canvas: HTMLCanvasElement) {
    const zIndex = Number.parseInt(window.getComputedStyle(canvas).zIndex || "0", 10);
    if (Number.isFinite(zIndex)) {
        return zIndex;
    }
    const layerId = screenshotCanvasLayerId(canvas);
    return layerId == null ? 0 : layerId * 2;
}

function hasScreenshotScrollerOrder(layers: ScreenshotCanvasLayer[]) {
    // Settled scrollers have distinct paint keys. Use the existing slot order
    // for the whole capture if placement is incomplete. A pairwise fallback
    // could produce a cyclic sort.
    const owners = new Map<number, HTMLElement>();
    for (const {layerId, scrollerOrder} of layers) {
        if ((layerId === 0) !== (scrollerOrder.length === 0)) return false;
        for (const {owner, zIndex} of scrollerOrder) {
            if (!Number.isFinite(zIndex) || (owners.has(zIndex) && owners.get(zIndex) !== owner)) return false;
            owners.set(zIndex, owner);
        }
    }
    return true;
}

function compareScreenshotCanvasLayers(left: ScreenshotCanvasLayer, right: ScreenshotCanvasLayer, useScrollerOrder: boolean) {
    if (left.zIndex !== right.zIndex) {
        return left.zIndex - right.zIndex;
    }
    if (useScrollerOrder) {
        // All island canvases use local z=0. Compare sibling scrollers at the
        // first divergent ancestor, painting an owner's canvas before its children.
        const a = left.scrollerOrder, b = right.scrollerOrder;
        for (let i = 0; i < Math.min(a.length, b.length); i++) {
            if (a[i].zIndex !== b[i].zIndex) return a[i].zIndex - b[i].zIndex;
        }
        if (a.length !== b.length) return a.length - b.length;
    }
    if (left.layerId !== right.layerId) {
        return left.layerId - right.layerId;
    }
    return left.index - right.index;
}

function screenshotScrollerOrder(canvas: HTMLCanvasElement, mount: HTMLElement): ScreenshotScroller[] | undefined {
    if (canvas.closest('[data-role="canvas-pool-host"]')) {
        return;
    }
    if (canvas.width <= 1 || canvas.height <= 1) {
        return;
    }
    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) {
        return;
    }

    // Snapshot the displayed ancestry during the visibility check, before
    // asynchronous readback can replace a front or reassign a physical slot.
    const order: ScreenshotScroller[] = [];
    let current: HTMLElement | null = canvas;
    while (current != null) {
        const style = window.getComputedStyle(current);
        if (
            style.display === "none"
            || style.visibility === "hidden"
            || style.visibility === "collapse"
        ) {
            return;
        }
        if (current === mount) {
            return order.reverse();
        }
        if (current.classList.contains(SCROLLER_CONTAINER)) {
            order.push({owner: current, zIndex: Number.parseInt(style.zIndex, 10)});
        }
        current = current.parentElement;
    }
}

function screenshotRectInMount(element: Element, mount: HTMLElement): ScreenshotRect {
    const elementRect = element.getBoundingClientRect();
    const mountRect = mount.getBoundingClientRect();
    return {
        left: elementRect.left - mountRect.left,
        top: elementRect.top - mountRect.top,
        right: elementRect.right - mountRect.left,
        bottom: elementRect.bottom - mountRect.top,
    };
}

function screenshotClipRectInMount(element: Element, mount: HTMLElement): ScreenshotRect {
    let clip: ScreenshotRect = {
        left: 0,
        top: 0,
        right: mount.clientWidth,
        bottom: mount.clientHeight,
    };

    let current = element.parentElement;
    while (current instanceof HTMLElement) {
        const style = window.getComputedStyle(current);
        if (current === mount || screenshotElementOverflowClips(style)) {
            const nextClip = intersectScreenshotRects(clip, screenshotRectInMount(current, mount));
            if (nextClip == null) {
                return { left: 0, top: 0, right: 0, bottom: 0 };
            }
            clip = nextClip;
        }
        const clipPathRect = screenshotClipPathRectInMount(current, mount, style);
        if (clipPathRect != null) {
            const nextClip = intersectScreenshotRects(clip, clipPathRect);
            if (nextClip == null) {
                return { left: 0, top: 0, right: 0, bottom: 0 };
            }
            clip = nextClip;
        }
        if (current === mount) {
            break;
        }
        current = current.parentElement;
    }

    return clip;
}

function applyScreenshotCanvasClips(
    ctx: CanvasRenderingContext2D,
    element: Element,
    mount: HTMLElement,
    scaleX: number,
    scaleY: number,
    includeSelf: boolean = false,
) {
    let current: Element | null = includeSelf ? element : element.parentElement;
    while (current instanceof HTMLElement) {
        const style = window.getComputedStyle(current);
        if (current === mount || screenshotElementOverflowClips(style)) {
            clipCanvasToScreenshotRect(
                ctx,
                screenshotRectInMount(current, mount),
                scaleX,
                scaleY,
            );
        }
        for (const pathData of screenshotClipPathData(style)) {
            const scrollerScroll = screenshotAncestorScrollerScrollOffset(current, mount);
            ctx.setTransform(
                scaleX,
                0,
                0,
                scaleY,
                -scrollerScroll.x * scaleX,
                -scrollerScroll.y * scaleY,
            );
            ctx.clip(new Path2D(pathData));
            ctx.setTransform(1, 0, 0, 1, 0, 0);
        }
        if (current === mount) {
            break;
        }
        current = current.parentElement;
    }
}

function screenshotAncestorScrollerScrollOffset(element: Element, mount: HTMLElement) {
    let x = 0;
    let y = 0;
    let current = element.parentElement;
    while (current instanceof HTMLElement) {
        if (current.classList.contains(SCROLLER_CONTAINER)) {
            x += current.scrollLeft;
            y += current.scrollTop;
        }
        if (current === mount) {
            break;
        }
        current = current.parentElement;
    }
    return { x, y };
}

function clipCanvasToScreenshotRect(
    ctx: CanvasRenderingContext2D,
    rect: ScreenshotRect,
    scaleX: number,
    scaleY: number,
) {
    ctx.beginPath();
    ctx.rect(
        rect.left * scaleX,
        rect.top * scaleY,
        screenshotRectWidth(rect) * scaleX,
        screenshotRectHeight(rect) * scaleY,
    );
    ctx.clip();
}

function screenshotElementOverflowClips(style: CSSStyleDeclaration) {
    return screenshotOverflowClips(style.overflow)
        || screenshotOverflowClips(style.overflowX)
        || screenshotOverflowClips(style.overflowY);
}

function screenshotOverflowClips(value: string) {
    return value === "hidden"
        || value === "scroll"
        || value === "auto"
        || value === "clip";
}

function screenshotClipPathRectInMount(
    element: Element,
    mount: HTMLElement,
    style: CSSStyleDeclaration,
): ScreenshotRect | null {
    const scrollerScroll = screenshotAncestorScrollerScrollOffset(element, mount);
    const pathRects = screenshotClipPathData(style)
        .map(svgPathBounds)
        .map((rect) => rect == null
            ? null
            : translateScreenshotRect(rect, -scrollerScroll.x, -scrollerScroll.y))
        .filter((rect): rect is ScreenshotRect => rect != null);
    if (pathRects.length === 0) {
        return null;
    }
    return pathRects.reduce<ScreenshotRect | null>(
        (acc, rect) => acc == null ? rect : unionScreenshotRects(acc, rect),
        null,
    );
}

function screenshotClipPathData(style: CSSStyleDeclaration) {
    const clipPath = screenshotClipPathElement(style);
    if (clipPath == null) {
        return [];
    }

    const paths: string[] = [];
    collectScreenshotClipPathData(clipPath, paths);
    return paths;
}

function collectScreenshotClipPathData(element: Element, paths: string[]) {
    if (element instanceof SVGPathElement) {
        const pathData = element.getAttribute("d");
        if (pathData != null && pathData.length > 0) {
            paths.push(pathData);
        }
        return;
    }

    Array.from(element.children).forEach((child) => {
        collectScreenshotClipPathData(child, paths);
    });
}

function screenshotClipPathElement(style: CSSStyleDeclaration): SVGClipPathElement | null {
    const clipPathValue = screenshotClipPathValue(style);
    if (clipPathValue == null) {
        return null;
    }

    const match = clipPathValue.match(/url\(["']?#([^"')]+)["']?\)/);
    if (match == null) {
        return null;
    }
    const element = document.getElementById(match[1]);
    return element instanceof SVGClipPathElement ? element : null;
}

function screenshotClipPathValue(style: CSSStyleDeclaration): string | null {
    const webkitClipPath = (style as CSSStyleDeclaration & { webkitClipPath?: string }).webkitClipPath;
    const clipPath = style.clipPath && style.clipPath !== "none"
        ? style.clipPath
        : webkitClipPath;
    return clipPath && clipPath !== "none" ? clipPath : null;
}

function svgPathBounds(pathData: string): ScreenshotRect | null {
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", pathData);
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.style.position = "absolute";
    svg.style.width = "0";
    svg.style.height = "0";
    svg.style.pointerEvents = "none";
    svg.appendChild(path);
    document.body.appendChild(svg);
    let rect: ScreenshotRect | null = null;
    try {
        const bounds = path.getBBox();
        if (bounds.width > 0 && bounds.height > 0) {
            rect = {
                left: bounds.x,
                top: bounds.y,
                right: bounds.x + bounds.width,
                bottom: bounds.y + bounds.height,
            };
        }
    } finally {
        svg.remove();
    }
    return rect;
}

function intersectScreenshotRects(
    left: ScreenshotRect,
    right: ScreenshotRect,
): ScreenshotRect | null {
    const intersection = {
        left: Math.max(left.left, right.left),
        top: Math.max(left.top, right.top),
        right: Math.min(left.right, right.right),
        bottom: Math.min(left.bottom, right.bottom),
    };
    if (intersection.right <= intersection.left || intersection.bottom <= intersection.top) {
        return null;
    }
    return intersection;
}

function unionScreenshotRects(left: ScreenshotRect, right: ScreenshotRect): ScreenshotRect {
    return {
        left: Math.min(left.left, right.left),
        top: Math.min(left.top, right.top),
        right: Math.max(left.right, right.right),
        bottom: Math.max(left.bottom, right.bottom),
    };
}

function translateScreenshotRect(
    rect: ScreenshotRect,
    x: number,
    y: number,
): ScreenshotRect {
    return {
        left: rect.left + x,
        top: rect.top + y,
        right: rect.right + x,
        bottom: rect.bottom + y,
    };
}

function screenshotRectWidth(rect: ScreenshotRect) {
    return Math.max(0, rect.right - rect.left);
}

function screenshotRectHeight(rect: ScreenshotRect) {
    return Math.max(0, rect.bottom - rect.top);
}

function isScreenshotIgnoredElement(element: Element): boolean {
    if (element.tagName === 'IMG') {
        return true;
    }

    if (isPlainTextNativeLeaf(element)) {
        return true;
    }

    return element.tagName === 'CANVAS'
        && element.classList.contains(CANVAS_CLASS);
}

async function captureTransparentNativeOverlay(
    target: HTMLElement,
    mount: HTMLElement,
    scale: number,
    layers: RenderLayerManager,
) {
    const capture = async (background: string) => {
        // html2canvas's foreignObject renderer scales both its SVG viewport and
        // its context. Below 1x it clips the clone and both background plates.
        const plate = await captureNativeOverlayAgainstBackground(target, mount, Math.max(scale, 1), background, layers);
        if (scale >= 1) return plate;
        const small = document.createElement('canvas');
        small.width = Math.max(1, Math.round(plate.width * scale));
        small.height = Math.max(1, Math.round(plate.height * scale));
        const context = small.getContext('2d');
        if (!context) throw new Error('Could not resize the native overlay');
        context.drawImage(plate, 0, 0, small.width, small.height);
        return small;
    };
    const black = await capture(SCREENSHOT_OVERLAY_BLACK);
    const white = await capture(SCREENSHOT_OVERLAY_WHITE);
    return reconstructTransparentOverlay(black, white);
}

function captureNativeOverlayAgainstBackground(
    target: HTMLElement,
    mount: HTMLElement,
    scale: number,
    backgroundColor: string,
    layers: RenderLayerManager,
) {
    const scrollerPositions = collectScreenshotScrollerPositions(target);
    const applyMasks = layers.snapshotMasks(target);
    return html2canvas(target, {
        backgroundColor,
        useCORS: true,
        allowTaint: false,
        foreignObjectRendering: true,
        scale,
        width: mount.clientWidth,
        height: mount.clientHeight,
        windowWidth: mount.clientWidth,
        windowHeight: mount.clientHeight,
        onclone: (async (clonedDocument: Document, clonedMount: HTMLElement) => {
            applyMasks(clonedMount);
            await syncRegisteredFontsToDocument(clonedDocument);
            await injectRegisteredFontCssIntoElement(clonedDocument, clonedMount);

            clonedDocument.documentElement.style.width = `${mount.clientWidth}px`;
            clonedDocument.documentElement.style.height = `${mount.clientHeight}px`;
            clonedDocument.documentElement.style.backgroundColor = backgroundColor;
            clonedDocument.body.style.width = `${mount.clientWidth}px`;
            clonedDocument.body.style.height = `${mount.clientHeight}px`;
            clonedDocument.body.style.backgroundColor = backgroundColor;
            clonedMount.style.width = `${mount.clientWidth}px`;
            clonedMount.style.height = `${mount.clientHeight}px`;
            clonedMount.style.backgroundColor = backgroundColor;

            clonedMount
                .querySelectorAll(`.${NATIVE_OVERLAY_CLASS}`)
                .forEach((overlayNode) => {
                    if (!(overlayNode instanceof HTMLElement)) {
                        return;
                    }
                    overlayNode.style.width = `${mount.clientWidth}px`;
                    overlayNode.style.height = `${mount.clientHeight}px`;
                });

            clonedMount
                .querySelectorAll(`canvas.${CANVAS_CLASS}`)
                .forEach((canvasNode) => {
                    if (!(canvasNode instanceof HTMLElement)) {
                        return;
                    }
                    canvasNode.style.display = 'none';
                });

            restoreClonedScrollerPositions(clonedMount, scrollerPositions);
            await waitForClonedAnimationFrame(clonedDocument);
        }) as unknown as (document: Document, element: HTMLElement) => void,
        ignoreElements: (overlayElement: Element) => isScreenshotIgnoredElement(overlayElement),
    });
}

type ScreenshotScrollerPosition = {
    id: string;
    scrollLeft: number;
    scrollTop: number;
};

function collectScreenshotScrollerPositions(root: HTMLElement): ScreenshotScrollerPosition[] {
    const scrollers = root.classList.contains(SCROLLER_CONTAINER)
        ? [root, ...Array.from(root.querySelectorAll(`.${SCROLLER_CONTAINER}`))]
        : Array.from(root.querySelectorAll(`.${SCROLLER_CONTAINER}`));
    return scrollers
        .reduce<ScreenshotScrollerPosition[]>((positions, element) => {
            if (!(element instanceof HTMLElement)) {
                return positions;
            }
            const id = element.getAttribute("pax_id");
            if (id == null) {
                return positions;
            }
            positions.push({
                id,
                scrollLeft: element.scrollLeft,
                scrollTop: element.scrollTop,
            });
            return positions;
        }, []);
}

function restoreClonedScrollerPositions(
    clonedRoot: HTMLElement,
    positions: ScreenshotScrollerPosition[],
) {
    positions.forEach((position) => {
        const selector = `.${SCROLLER_CONTAINER}[pax_id="${CSS.escape(position.id)}"]`;
        const clone = clonedRoot.querySelector(selector);
        if (!(clone instanceof HTMLElement)) {
            return;
        }
        clone.scrollLeft = position.scrollLeft;
        clone.scrollTop = position.scrollTop;
    });
}

function waitForClonedAnimationFrame(clonedDocument: Document) {
    return waitForDocumentFrame(clonedDocument, HIDDEN_TAB_FRAME_FALLBACK_MS);
}

function reconstructTransparentOverlay(
    blackCanvas: HTMLCanvasElement,
    whiteCanvas: HTMLCanvasElement,
) {
    if (blackCanvas.width !== whiteCanvas.width || blackCanvas.height !== whiteCanvas.height) {
        return blackCanvas;
    }

    const blackContext = blackCanvas.getContext('2d');
    const whiteContext = whiteCanvas.getContext('2d');
    if (!blackContext || !whiteContext) {
        return blackCanvas;
    }

    const blackImage = blackContext.getImageData(0, 0, blackCanvas.width, blackCanvas.height);
    const whiteImage = whiteContext.getImageData(0, 0, whiteCanvas.width, whiteCanvas.height);
    const blackData = blackImage.data;
    const whiteData = whiteImage.data;

    for (let index = 0; index < blackData.length; index += 4) {
        const inverseAlpha = clampByte(Math.max(
            whiteData[index] - blackData[index],
            whiteData[index + 1] - blackData[index + 1],
            whiteData[index + 2] - blackData[index + 2],
        ));
        const alpha = 255 - inverseAlpha;
        if (alpha <= 0) {
            blackData[index] = 0;
            blackData[index + 1] = 0;
            blackData[index + 2] = 0;
            blackData[index + 3] = 0;
            continue;
        }

        blackData[index] = clampByte(Math.round((blackData[index] * 255) / alpha));
        blackData[index + 1] = clampByte(Math.round((blackData[index + 1] * 255) / alpha));
        blackData[index + 2] = clampByte(Math.round((blackData[index + 2] * 255) / alpha));
        blackData[index + 3] = alpha;
    }

    blackContext.putImageData(blackImage, 0, 0);
    return blackCanvas;
}

function clampByte(value: number) {
    return Math.min(255, Math.max(0, value));
}

function drawNativeControlFallbacks(
    ctx: CanvasRenderingContext2D,
    mount: HTMLElement,
    outputWidth: number,
    outputHeight: number,
) {
    const scaleX = outputWidth / Math.max(mount.clientWidth, 1);
    const scaleY = outputHeight / Math.max(mount.clientHeight, 1);

    mount.querySelectorAll(`.${NATIVE_LEAF_CLASS}`).forEach((leafNode) => {
        if (!(leafNode instanceof HTMLElement)) {
            return;
        }
        const control = leafNode.firstElementChild;
        if (!isDrawableNativeControl(control)) {
            return;
        }

        const leafStyle = window.getComputedStyle(leafNode);
        const transform = leafStyle.transform !== 'none'
            ? new DOMMatrixReadOnly(leafStyle.transform)
            : new DOMMatrixReadOnly();
        const scrollerScroll = screenshotAncestorScrollerScrollOffset(leafNode, mount);

        ctx.save();
        applyScreenshotCanvasClips(ctx, leafNode, mount, scaleX, scaleY, true);
        ctx.globalAlpha *= Number.parseFloat(leafStyle.opacity || '1') || 1;
        ctx.setTransform(scaleX, 0, 0, scaleY, 0, 0);
        ctx.transform(
            transform.a,
            transform.b,
            transform.c,
            transform.d,
            transform.e - scrollerScroll.x,
            transform.f - scrollerScroll.y,
        );

        if (control instanceof HTMLButtonElement) {
            drawButtonControlFallback(ctx, control);
        } else if (control instanceof HTMLSelectElement) {
            drawSelectControlFallback(ctx, control);
        } else if (control instanceof HTMLInputElement) {
            if (control.type === 'checkbox') {
                drawCheckboxControlFallback(ctx, control);
            } else if (control.type === 'range') {
                drawRangeControlFallback(ctx, control);
            } else {
                drawTextboxControlFallback(ctx, control);
            }
        } else if (control instanceof HTMLFieldSetElement) {
            drawRadioListControlFallback(ctx, leafNode, control);
        }

        ctx.restore();
    });
}

function isDrawableNativeControl(element: Element | null): element is HTMLElement {
    return element instanceof HTMLButtonElement
        || element instanceof HTMLSelectElement
        || element instanceof HTMLInputElement
        || element instanceof HTMLFieldSetElement;
}

function drawButtonControlFallback(ctx: CanvasRenderingContext2D, button: HTMLButtonElement) {
    const style = window.getComputedStyle(button);
    const box = controlLocalBox(button);
    drawStyledControlBox(ctx, box, style);

    const textContainer = button.querySelector(`.${BUTTON_TEXT_CONTAINER_CLASS}`);
    const textElement = textContainer?.firstElementChild instanceof HTMLElement
        ? textContainer.firstElementChild
        : button;
    const textStyle = window.getComputedStyle(textElement);
    const text = (textElement.textContent ?? button.textContent ?? '').trim();
    drawControlText(ctx, text, textStyle, {
        x: box.x + parseCssPx(style.paddingLeft, 0),
        y: box.y,
        width: Math.max(0, box.width - parseCssPx(style.paddingLeft, 0) - parseCssPx(style.paddingRight, 0)),
        height: box.height,
    }, 'center');
}

function drawSelectControlFallback(ctx: CanvasRenderingContext2D, select: HTMLSelectElement) {
    const style = window.getComputedStyle(select);
    const box = controlLocalBox(select);
    drawStyledControlBox(ctx, box, style);

    const selected = select.options.item(select.selectedIndex);
    const label = selected?.textContent ?? '';
    const paddingLeft = parseCssPx(style.paddingLeft, 10);
    const arrowWidth = Math.min(28, box.width * 0.18);
    drawControlText(ctx, label, style, {
        x: box.x + paddingLeft,
        y: box.y,
        width: Math.max(0, box.width - paddingLeft - arrowWidth),
        height: box.height,
    }, 'left');

    const arrowCenterX = box.x + box.width - arrowWidth * 0.5;
    const arrowCenterY = box.y + box.height * 0.5;
    ctx.save();
    ctx.strokeStyle = nonTransparentColor(style.color, '#000000');
    ctx.lineWidth = 1.5;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.beginPath();
    ctx.moveTo(arrowCenterX - 5, arrowCenterY - 3);
    ctx.lineTo(arrowCenterX, arrowCenterY + 3);
    ctx.lineTo(arrowCenterX + 5, arrowCenterY - 3);
    ctx.stroke();
    ctx.restore();
}

function drawTextboxControlFallback(ctx: CanvasRenderingContext2D, input: HTMLInputElement) {
    const style = window.getComputedStyle(input);
    const box = controlLocalBox(input);
    drawStyledControlBox(ctx, box, style);

    const paddingLeft = parseCssPx(style.paddingLeft, 8);
    const paddingRight = parseCssPx(style.paddingRight, 8);
    const value = input.value.length > 0 ? input.value : input.placeholder;
    drawControlText(ctx, value, style, {
        x: box.x + paddingLeft,
        y: box.y,
        width: Math.max(0, box.width - paddingLeft - paddingRight),
        height: box.height,
    }, textAlignForControl(style, 'left'));
}

function drawCheckboxControlFallback(ctx: CanvasRenderingContext2D, input: HTMLInputElement) {
    const style = window.getComputedStyle(input);
    const box = controlLocalBox(input);
    drawStyledControlBox(ctx, box, style);

    if (!input.checked) {
        return;
    }

    ctx.save();
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = Math.max(2, Math.min(box.width, box.height) * 0.12);
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.beginPath();
    ctx.moveTo(box.x + box.width * 0.24, box.y + box.height * 0.53);
    ctx.lineTo(box.x + box.width * 0.43, box.y + box.height * 0.72);
    ctx.lineTo(box.x + box.width * 0.76, box.y + box.height * 0.30);
    ctx.stroke();
    ctx.restore();
}

function drawRadioListControlFallback(
    ctx: CanvasRenderingContext2D,
    leaf: HTMLElement,
    fieldset: HTMLFieldSetElement,
) {
    Array.from(fieldset.children).forEach((row) => {
        if (!(row instanceof HTMLElement)) {
            return;
        }
        const input = row.querySelector('input[type="radio"]');
        const label = row.querySelector('label');
        if (!(input instanceof HTMLInputElement)) {
            return;
        }
        const inputStyle = window.getComputedStyle(input);
        const inputBox = controlLocalBox(input, leaf);
        drawStyledControlBox(ctx, inputBox, inputStyle);
        if (input.checked) {
            ctx.save();
            ctx.fillStyle = '#ffffff';
            ctx.beginPath();
            ctx.arc(
                inputBox.x + inputBox.width * 0.5,
                inputBox.y + inputBox.height * 0.5,
                Math.min(inputBox.width, inputBox.height) * 0.20,
                0,
                Math.PI * 2,
            );
            ctx.fill();
            ctx.restore();
        }

        if (label instanceof HTMLElement) {
            const labelStyle = window.getComputedStyle(label);
            const labelBox = controlLocalBox(label, leaf);
            drawControlText(ctx, label.textContent ?? '', labelStyle, {
                x: labelBox.x,
                y: labelBox.y,
                width: Math.max(labelBox.width, leaf.offsetWidth - labelBox.x),
                height: Math.max(labelBox.height, inputBox.height),
            }, 'left');
        }
    });
}

function drawRangeControlFallback(ctx: CanvasRenderingContext2D, input: HTMLInputElement) {
    const style = window.getComputedStyle(input);
    const box = controlLocalBox(input);
    const min = Number.parseFloat(input.min || '0');
    const max = Number.parseFloat(input.max || '100');
    const value = Number.parseFloat(input.value || '0');
    const t = max > min ? Math.min(1, Math.max(0, (value - min) / (max - min))) : 0;
    const trackHeight = Math.max(4, Math.min(8, box.height * 0.28));
    const radius = Math.max(trackHeight * 0.5, parseCssPx(style.borderRadius, 0));
    const trackY = box.y + (box.height - trackHeight) * 0.5;
    const thumbRadius = Math.max(7, Math.min(11, box.height * 0.42));
    const thumbX = box.x + thumbRadius + t * Math.max(0, box.width - thumbRadius * 2);
    const trackX = box.x + thumbRadius;
    const trackWidth = Math.max(0, box.width - thumbRadius * 2);
    const accent = nonTransparentColor(style.accentColor, '#899006');
    const background = nonTransparentColor(style.backgroundColor, '#f7d894');

    ctx.save();
    ctx.fillStyle = background;
    roundedRectPath(ctx, trackX, trackY, trackWidth, trackHeight, radius);
    ctx.fill();
    ctx.fillStyle = accent;
    roundedRectPath(ctx, trackX, trackY, Math.max(0, thumbX - trackX), trackHeight, radius);
    ctx.fill();
    ctx.fillStyle = accent;
    ctx.beginPath();
    ctx.arc(thumbX, box.y + box.height * 0.5, thumbRadius, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
}

type NativeControlBox = {
    x: number;
    y: number;
    width: number;
    height: number;
};

function controlLocalBox(element: HTMLElement, ancestor?: HTMLElement): NativeControlBox {
    const targetAncestor = ancestor ?? element.parentElement;
    if (targetAncestor != null && targetAncestor !== element.parentElement) {
        return {
            x: Math.max(0, element.offsetLeft),
            y: Math.max(0, element.offsetTop),
            width: element.offsetWidth || parseCssPx(window.getComputedStyle(element).width, 0),
            height: element.offsetHeight || parseCssPx(window.getComputedStyle(element).height, 0),
        };
    }
    const style = window.getComputedStyle(element);
    return {
        x: element.offsetLeft || 0,
        y: element.offsetTop || 0,
        width: element.offsetWidth || parseCssPx(style.width, element.getBoundingClientRect().width),
        height: element.offsetHeight || parseCssPx(style.height, element.getBoundingClientRect().height),
    };
}

function drawStyledControlBox(
    ctx: CanvasRenderingContext2D,
    box: NativeControlBox,
    style: CSSStyleDeclaration,
) {
    if (box.width <= 0 || box.height <= 0) {
        return;
    }

    const radius = parseCssPx(style.borderRadius, 0);
    const background = nonTransparentColor(style.backgroundColor, 'transparent');
    const borderWidth = parseCssPx(style.borderWidth, 0);
    const borderColor = nonTransparentColor(style.borderColor, 'transparent');

    ctx.save();
    if (background !== 'transparent') {
        ctx.fillStyle = background;
        roundedRectPath(ctx, box.x, box.y, box.width, box.height, radius);
        ctx.fill();
    }
    if (borderWidth > 0 && borderColor !== 'transparent') {
        ctx.strokeStyle = borderColor;
        ctx.lineWidth = borderWidth;
        roundedRectPath(
            ctx,
            box.x + borderWidth * 0.5,
            box.y + borderWidth * 0.5,
            Math.max(0, box.width - borderWidth),
            Math.max(0, box.height - borderWidth),
            Math.max(0, radius - borderWidth * 0.5),
        );
        ctx.stroke();
    }
    ctx.restore();
}

function drawControlText(
    ctx: CanvasRenderingContext2D,
    text: string,
    style: CSSStyleDeclaration,
    box: NativeControlBox,
    fallbackAlign: CanvasTextAlign,
) {
    if (text.length === 0 || box.width <= 0 || box.height <= 0) {
        return;
    }

    ctx.save();
    ctx.fillStyle = style.color;
    ctx.font = style.font;
    ctx.textBaseline = 'middle';
    ctx.textAlign = textAlignForControl(style, fallbackAlign);
    ctx.direction = (style.direction as CanvasDirection) || 'ltr';
    applyCanvasTypography(ctx, style);

    let x = box.x;
    if (ctx.textAlign === 'center') {
        x += box.width * 0.5;
    } else if (ctx.textAlign === 'right' || ctx.textAlign === 'end') {
        x += box.width;
    }
    ctx.fillText(text, x, box.y + box.height * 0.5, box.width);
    ctx.restore();
}

function textAlignForControl(
    style: CSSStyleDeclaration,
    fallback: CanvasTextAlign,
): CanvasTextAlign {
    const textAlign = style.textAlign as CanvasTextAlign;
    return textAlign && textAlign !== 'start' ? textAlign : fallback;
}

function roundedRectPath(
    ctx: CanvasRenderingContext2D,
    x: number,
    y: number,
    width: number,
    height: number,
    radius: number,
) {
    const r = Math.max(0, Math.min(radius, width * 0.5, height * 0.5));
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.lineTo(x + width - r, y);
    ctx.quadraticCurveTo(x + width, y, x + width, y + r);
    ctx.lineTo(x + width, y + height - r);
    ctx.quadraticCurveTo(x + width, y + height, x + width - r, y + height);
    ctx.lineTo(x + r, y + height);
    ctx.quadraticCurveTo(x, y + height, x, y + height - r);
    ctx.lineTo(x, y + r);
    ctx.quadraticCurveTo(x, y, x + r, y);
    ctx.closePath();
}

function parseCssPx(value: string | null | undefined, fallback: number) {
    if (value == null || value.length === 0) {
        return fallback;
    }
    const parsed = Number.parseFloat(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function nonTransparentColor(value: string | null | undefined, fallback: string) {
    if (value == null || value.length === 0 || value === 'transparent') {
        return fallback;
    }
    if (/rgba\([^)]*,\s*0(?:\.0+)?\s*\)$/i.test(value)) {
        return fallback;
    }
    return value;
}

async function injectRegisteredFontCssIntoElement(targetDocument: Document, targetElement: HTMLElement) {
    if (targetElement.querySelector(`style[${SCREENSHOT_FONT_STYLE_ATTRIBUTE}]`)) {
        return;
    }

    const fontCss = (await getRegisteredFontCssText()).trim();
    if (fontCss.length === 0) {
        return;
    }

    // html2canvas serializes the cloned mount subtree into the foreignObject image;
    // styles injected only into clonedDocument.head are not carried into that snapshot.
    const style = targetDocument.createElement('style');
    style.setAttribute(SCREENSHOT_FONT_STYLE_ATTRIBUTE, 'true');
    style.textContent = fontCss;
    targetElement.prepend(style);
}

function injectScrollerChromeCss(targetDocument: Document) {
    if (targetDocument.head?.querySelector(`style[${SCROLLER_CHROME_STYLE_ATTRIBUTE}]`)) {
        return;
    }

    const style = targetDocument.createElement('style');
    style.setAttribute(SCROLLER_CHROME_STYLE_ATTRIBUTE, 'true');
    style.textContent = `
        .${SCROLLER_CONTAINER} {
            scrollbar-color: rgba(128, 138, 150, 0.72) transparent;
            scrollbar-width: thin;
        }

        .${SCROLLER_CONTAINER}::-webkit-scrollbar {
            width: 12px;
            height: 12px;
            background: transparent;
        }

        .${SCROLLER_CONTAINER}::-webkit-scrollbar-track,
        .${SCROLLER_CONTAINER}::-webkit-scrollbar-corner {
            background: transparent;
        }

        .${SCROLLER_CONTAINER}::-webkit-scrollbar-thumb {
            background-color: rgba(128, 138, 150, 0.72);
            border-radius: 999px;
            border: 3px solid transparent;
            background-clip: padding-box;
        }
    `;
    (targetDocument.head ?? targetDocument.documentElement).appendChild(style);
}

function getElementComputedStyle(element: Element): CSSStyleDeclaration | null {
    const defaultView = element.ownerDocument?.defaultView;
    if (!defaultView) {
        return null;
    }

    return defaultView.getComputedStyle(element);
}

function isElementWithTextContent(element: Element): element is HTMLElement {
    return element.nodeType === Node.ELEMENT_NODE && 'innerText' in element;
}

function isMaskedNativeLeaf(element: Element): boolean {
    const computedStyle = getElementComputedStyle(element);
    if (!computedStyle) {
        return false;
    }

    const webkitMaskImage = (computedStyle as CSSStyleDeclaration & { webkitMaskImage?: string }).webkitMaskImage;
    return computedStyle.maskImage !== 'none'
        || (!!webkitMaskImage && webkitMaskImage !== 'none');
}

function isPlainTextNativeLeaf(element: Element): boolean {
    if (element.nodeType !== Node.ELEMENT_NODE) {
        return false;
    }

    if (!element.classList.contains(NATIVE_LEAF_CLASS)) {
        return false;
    }

    if (element.querySelector('input, button, select, textarea, iframe, img, video, canvas')) {
        return false;
    }

    const textChild = element.firstElementChild;
    if (!(textChild instanceof HTMLElement)) {
        return false;
    }

    if (isMaskedNativeLeaf(element)) {
        return false;
    }

    return isElementWithTextContent(textChild)
        && textChild.children.length === 0
        && textChild.innerText.trim().length > 0;
}

function drawPlainTextNativeLeaves(
    ctx: CanvasRenderingContext2D,
    mount: HTMLElement,
    outputWidth: number,
    outputHeight: number,
) {
    const scaleX = outputWidth / Math.max(mount.clientWidth, 1);
    const scaleY = outputHeight / Math.max(mount.clientHeight, 1);

    mount.querySelectorAll(`.${NATIVE_LEAF_CLASS}`).forEach((leafNode) => {
        if (!(leafNode instanceof HTMLElement) || !isPlainTextNativeLeaf(leafNode)) {
            return;
        }

        const textChild = leafNode.firstElementChild;
        if (!(textChild instanceof HTMLElement)) {
            return;
        }

        const leafRect = leafNode.getBoundingClientRect();
        const textStyle = window.getComputedStyle(textChild);
        const leafStyle = window.getComputedStyle(leafNode);
        const text = textChild.innerText;
        if (text.length === 0) {
            return;
        }

        ctx.save();
        applyScreenshotCanvasClips(ctx, leafNode, mount, scaleX, scaleY, true);
        ctx.globalAlpha *= Number.parseFloat(leafStyle.opacity || '1') || 1;
        ctx.fillStyle = textStyle.color;
        ctx.font = textStyle.font;
        ctx.textAlign = (textStyle.textAlign as CanvasTextAlign) || 'left';
        ctx.textBaseline = 'middle';
        ctx.direction = (textStyle.direction as CanvasDirection) || 'ltr';
        applyCanvasTypography(ctx, textStyle);

        const transform = leafStyle.transform !== 'none'
            ? new DOMMatrixReadOnly(leafStyle.transform)
            : new DOMMatrixReadOnly();
        const scrollerScroll = screenshotAncestorScrollerScrollOffset(leafNode, mount);
        const fontSize = Number.parseFloat(textStyle.fontSize || '16');
        const lineHeight = Number.parseFloat(textStyle.lineHeight || '') || fontSize * 1.2;
        const localWidth = Number.parseFloat(leafStyle.width || '') || leafNode.offsetWidth || leafRect.width;
        const localHeight = Number.parseFloat(leafStyle.height || '') || leafNode.offsetHeight || leafRect.height;
        const preservesWhitespace = textStyle.whiteSpace.includes("pre");
        const lines = preservesWhitespace ? text.split('\n') : wrapPlainText(text, localWidth, ctx);
        const totalTextHeight = lineHeight * lines.length;

        ctx.setTransform(scaleX, 0, 0, scaleY, 0, 0);
        ctx.transform(
            transform.a,
            transform.b,
            transform.c,
            transform.d,
            transform.e - scrollerScroll.x,
            transform.f - scrollerScroll.y,
        );

        let x = 0;
        switch (ctx.textAlign) {
            case 'center':
                x = localWidth / 2;
                break;
            case 'right':
            case 'end':
                x = localWidth;
                break;
            default:
                x = 0;
        }

        const startY = (localHeight - totalTextHeight) / 2 + lineHeight / 2;
        lines.forEach((line, index) => {
            if (preservesWhitespace) {
                ctx.fillText(line, x, startY + index * lineHeight);
            } else {
                ctx.fillText(line, x, startY + index * lineHeight, localWidth);
            }
        });
        ctx.restore();
    });
}

function applyCanvasTypography(ctx: CanvasRenderingContext2D, textStyle: CSSStyleDeclaration) {
    // Computed CSS strings can include values outside the canvas keyword enums
    // (for example, percentage font-stretch). Leave those canvas settings intact.
    switch (textStyle.fontKerning) {
        case "auto": case "normal": case "none":
            ctx.fontKerning = textStyle.fontKerning;
    }
    switch (textStyle.fontStretch) {
        case "ultra-condensed": case "extra-condensed": case "condensed":
        case "semi-condensed": case "normal": case "semi-expanded":
        case "expanded": case "extra-expanded": case "ultra-expanded":
            ctx.fontStretch = textStyle.fontStretch;
    }
    switch (textStyle.fontVariantCaps) {
        case "normal": case "small-caps": case "all-small-caps":
        case "petite-caps": case "all-petite-caps": case "unicase": case "titling-caps":
            ctx.fontVariantCaps = textStyle.fontVariantCaps;
    }
    ctx.letterSpacing = textStyle.letterSpacing;
    ctx.wordSpacing = textStyle.wordSpacing;
    switch (textStyle.textRendering) {
        case "auto": case "optimizeSpeed": case "optimizeLegibility": case "geometricPrecision":
            ctx.textRendering = textStyle.textRendering;
    }
}

function wrapPlainText(text: string, maxWidth: number, ctx: CanvasRenderingContext2D): string[] {
    const paragraphs = text.split('\n');
    const lines: string[] = [];

    paragraphs.forEach((paragraph) => {
        const words = paragraph.split(/\s+/).filter((word) => word.length > 0);
        if (words.length === 0) {
            lines.push('');
            return;
        }

        let currentLine = words[0]!;
        for (let index = 1; index < words.length; index += 1) {
            const candidate = `${currentLine} ${words[index]}`;
            if (ctx.measureText(candidate).width <= maxWidth) {
                currentLine = candidate;
            } else {
                lines.push(currentLine);
                currentLine = words[index]!;
            }
        }
        lines.push(currentLine);
    });

    return lines;
}

type ScrollerMeasurement = {
    scrollX: number;
    scrollY: number;
    presentationScrollX: number;
    presentationScrollY: number;
};

// A velocity is a standing request, not permission to interrupt native input.
// Keep ownership through contact and through the last uncommanded offset change.
class ScrollMotion {
    private velocity = 0;
    private contacts = 0;
    private resumeAfter = 0;
    private lastTime?: number;
    private target = 0;
    lastSentUserScrolling = false;

    constructor(private applied: number) {}

    get userScrolling() { return this.resumeAfter !== 0; }

    request(velocity: number) {
        this.velocity = Number.isFinite(velocity) ? velocity : 0;
        if (!this.velocity) this.lastTime = undefined;
    }

    seek(x: number) {
        this.applied = this.target = x;
        this.lastTime = undefined;
    }

    private yieldToInput(now: number) {
        this.resumeAfter = now + 600;
    }

    input(event: Event) {
        if (event.type === "wheel") {
            const wheel = event as WheelEvent;
            if (wheel.ctrlKey || (!wheel.deltaX && !wheel.shiftKey)) return;
        } else if (event.type !== "touchmove") {
            const count = (event as TouchEvent).changedTouches.length;
            this.contacts = Math.max(0, this.contacts + (event.type === "touchstart" ? count : -count));
        }
        this.yieldToInput(performance.now());
    }

    observe(x: number, now?: number) {
        if (this.applied !== x) {
            this.yieldToInput(now ?? performance.now());
        }
        this.applied = x;
    }

    advance(leaf: HTMLElement, now: number, enabled: boolean): boolean {
        if (!this.contacts && now >= this.resumeAfter) this.resumeAfter = 0;
        if (!enabled || !this.velocity) {
            this.lastTime = undefined;
            return false;
        }
        // Momentum can precede delivery of the corresponding scroll event.
        const x = leaf.scrollLeft;
        this.observe(x, now);
        const dt = now - (this.lastTime ?? now);
        this.lastTime = now;
        if (this.userScrolling || dt <= 0 || dt > 100) {
            this.target = x;
            return false;
        }
        // Keep the fractional remainder across pixel rounding, but not at a hard stop.
        this.target += this.velocity * dt / 1000;
        leaf.scrollLeft = this.target;
        this.applied = leaf.scrollLeft;
        if (Math.abs(this.target - this.applied) >= 1) this.target = this.applied;
        return this.applied !== x;
    }
}

type ScrollerMeasurementState = {
    autoScrollX?: ScrollMotion;
    awaitingInitialConfiguration: boolean;
    admissionScrollPending?: boolean;
    contentOriginX?: number;
    contentOriginY?: number;
    active: boolean;
    stableFrames: number;
    isRootScroller: boolean;
    delegatesToPageScroll: boolean;
    snapHostDelegatesToPageScroll: boolean;
    pageWidthLimit?: {windowWidth: number; clientWidth: number; fixedViewport: boolean};
    // `ScrollerUpdate` messages only include contentLayerId when it changes, but root page-scroll
    // delegation also needs the last engine-approved viewport/content metrics across later
    // scroll-only deltas.
    contentLayerId?: number;
    viewportWidth?: number;
    viewportHeight?: number;
    contentWidth?: number;
    contentHeight?: number;
    clipContent?: boolean;
    borderRadius?: number;
    transform: number[];
    presentationProjection?: number[];
    lastMeasuredScrollX: number;
    lastMeasuredScrollY: number;
    nativeScrollX?: number;
    nativeScrollY?: number;
    scrollRevisionX?: number;
    scrollRevisionY?: number;
    lastMeasuredPresentationScrollX: number;
    lastMeasuredPresentationScrollY: number;
    lastSentScrollX: number;
    lastSentScrollY: number;
    lastSentPresentationScrollX: number;
    lastSentPresentationScrollY: number;
    acknowledgeScrollX: boolean;
    acknowledgeScrollY: boolean;
    snapPointsX?: number[];
    snapPointsY?: number[];
};

type ScrollerUpdate = Omit<ScrollerUpdatePatch, 'fromPatch' | 'cleanUp'>;
type PendingScrollerUpdate = ScrollerUpdate & {id: number};

// A looping pane can change its coordinate origin in the same patch as its
// scroll command. Preserve the visitor's content-space position across that
// change: old native offset + old origin = new native offset + new origin.
function rebaseNativeScroll(native: number, command?: number, previousOrigin = 0, nextOrigin?: number) {
    if (command != null && nextOrigin != null && previousOrigin !== nextOrigin)
        return native + previousOrigin - nextOrigin;
}

type ScrollerDomHosts = {
    id: number;
    leaf: HTMLElement;
    innerPane: HTMLDivElement;
    snapHost: HTMLDivElement;
    canvasHost: HTMLDivElement;
    contentHost: HTMLDivElement;
    parked: boolean;
    warmed: boolean;
    vectorIslandEnabled: boolean;
};

type ScrollerWarmIntent = "active" | "prewarm" | "cold";

type ScrollerWarmCandidate = {
    id: number;
    hosts: ScrollerDomHosts;
    state: ScrollerMeasurementState;
    parentId?: number;
    intent: ScrollerWarmIntent;
    visibleBounds: AxisAlignedRect;
    distance: number;
    mandatory: boolean;
    coverageKey?: string;
};

type AxisAlignedRect = {
    left: number;
    top: number;
    right: number;
    bottom: number;
};

type SurfaceViewport = {
    ios: boolean;
    bounds: AxisAlignedRect;
    pageScroll?: {scrollX: number; scrollY: number};
};

type PresentationRecord = {
    presentedBounds?: AxisAlignedRect;
    presentedClipBounds?: AxisAlignedRect;
};

function browserCanvasPoolBudget() { return 64; }

function browserOwnedVectorScrollerIslandsEnabled() {
    return true;
}

function rectFromMessageBounds(bounds: number[]): AxisAlignedRect {
    return {
        left: bounds[0] ?? 0,
        top: bounds[1] ?? 0,
        right: bounds[2] ?? 0,
        bottom: bounds[3] ?? 0,
    };
}


function clampNumber(value: number, min: number, max: number) {
    return Math.max(min, Math.min(max, value));
}


function rectWidth(rect: AxisAlignedRect) {
    return Math.max(0, rect.right - rect.left);
}

function rectHeight(rect: AxisAlignedRect) {
    return Math.max(0, rect.bottom - rect.top);
}

function intersectRects(a: AxisAlignedRect, b: AxisAlignedRect): AxisAlignedRect {
    return {
        left: Math.max(a.left, b.left),
        top: Math.max(a.top, b.top),
        right: Math.min(a.right, b.right),
        bottom: Math.min(a.bottom, b.bottom),
    };
}

function sameScrollerBounds(dom: AxisAlignedRect, presented: AxisAlignedRect) {
    return nearlyEqual(dom.left, presented.left, 0.5) && nearlyEqual(dom.right, presented.right, 0.5)
        && nearlyEqual(dom.top, presented.top, 0.5) && nearlyEqual(dom.bottom, presented.bottom, 0.5);
}

function isTranslatedScroller(state?: ScrollerMeasurementState) {
    if (!state || state.delegatesToPageScroll || state.presentationProjection) return false;
    const t = state.transform;
    return t?.length === 6 && t[0] === 1 && t[1] === 0 && t[2] === 0 && t[3] === 1
        && Number.isFinite(t[4]) && Number.isFinite(t[5]);
}

// A perspective camera can still map the z=0 plane exactly to the viewport.
// Reject foreshortening before comparing the normalized plane to identity.
function isViewportPlane(projection?: number[]) {
    if (!projection?.length) return true;
    const w = projection[15];
    if (projection.length !== 16 || !(w > 0) || projection[3] !== 0 || projection[7] !== 0) return false;
    return isViewportAnchoredTransform([projection[0] / w, projection[1] / w, projection[4] / w,
        projection[5] / w, projection[12] / w, projection[13] / w]);
}

function isViewportAnchoredTransform(transform: number[]) {
    // Only translation is measured in pixels. A pixel tolerance on scale or
    // shear would admit even a rotated or half-size scroller.
    return transform?.length === 6
        && nearlyEqual(transform[0], 1, 1e-6)
        && nearlyEqual(transform[1], 0, 1e-6)
        && nearlyEqual(transform[2], 0, 1e-6)
        && nearlyEqual(transform[3], 1, 1e-6)
        && nearlyEqual(transform[4], 0)
        && nearlyEqual(transform[5], 0);
}

// These attributes participate in CSS selectors. Reassigning the same value
// is still a DOM mutation, even when an idle frame only samples the viewport.
function writePageViewport(host: HTMLElement, width: number, height: number, x: number, y: number) {
    const data = host.dataset;
    const w = String(width), h = String(height), sx = String(x), sy = String(y);
    if (data.viewportWidth !== w) data.viewportWidth = w;
    if (data.viewportHeight !== h) data.viewportHeight = h;
    if (data.approvedScrollX !== sx) data.approvedScrollX = sx;
    if (data.approvedScrollY !== sy) data.approvedScrollY = sy;
}

function nearlyEqual(a: number, b: number, tolerance = 1.5) {
    return Math.abs(a - b) <= tolerance;
}

function toCssColor(color: ColorGroup): string {
    if (color.Rgba != null) {
        let p = color.Rgba;
        return `rgba(${p[0] * 255},${p[1] * 255},${p[2] * 255},${p[3]})`; //Note that alpha channel expects [0.0, 1.0] in CSS
    } else {
        throw new TypeError("Unsupported Color Format");
    }        
}

const PAX_GENERATED_CODE_MARKUP_PREFIX = '<pre data-pax-code-markup="example-host" ';

function renderMarkdownTextContent(content: string): string {
    if (content.startsWith(PAX_GENERATED_CODE_MARKUP_PREFIX)) {
        return content;
    }
    return snarkdown(content);
}

function applyMarkdownLinkStyle(container: HTMLElement, style: TextStyle) {
    const css = container.style, font = style.font;
    css.setProperty("--pax-link-color", style.fill ? toCssColor(style.fill) : "");
    css.setProperty("--pax-link-size", style.font_size != null ? style.font_size + "px" : "");
    css.setProperty("--pax-link-family", font?.family ?? "");
    css.setProperty("--pax-link-weight", font?.weight != null ? String(font.mapFontWeight(font.weight)) : "");
    css.setProperty("--pax-link-style", font?.style != null ? font.mapFontStyle(font.style) : "");
}

function applyTextStyle(textContainer: HTMLElement, textElem: HTMLElement, style: TextStyle | undefined) {
    
    // Apply TextStyle from patch.style
    if (style) {
        if (style.font) {
            style.font.applyFontToDiv(textContainer);
        }
        if (style.fill) {
            textElem.style.color = toCssColor(style.fill);
        }
        if (style.font_size) {
            textElem.style.fontSize = style.font_size + "px";
        }
        if (style.underline != null) {
            textElem.style.textDecoration = style.underline ? 'underline' : 'none';
        }
        if (style.align_horizontal) {
            textContainer.style.display = "flex";
            textContainer.style.justifyContent = getJustifyContent(style.align_horizontal);
        }
        if (style.align_vertical) {
            textContainer.style.alignItems = getAlignItems(style.align_vertical);
        }
        if (style.align_multiline) {
            textElem.style.textAlign = getTextAlign(style.align_multiline);
        }
    }
}

function updateCommonProps(leaf: HTMLElement, patch: any, elem = leaf.firstChild as HTMLElement) {
    // Handle size_x and size_y
    if (patch.size_x != null) {
        elem!.style.width = patch.size_x + "px";
    }
    if (patch.size_y != null) {
        elem!.style.height = patch.size_y + "px";
    }
    // InlineFrame sends a complete placement. A matrix relative to the
    // scroller already shares the native content host's coordinate space.
    if (patch.transform != null) {
        leaf.style.transform = patch.transform_scroller != null
            ? packAffineCoeffsIntoMatrix3DString(patch.transform)
            : nativeWorldTransform(patch.transform);
    }
    if (patch.opacity != null) {
        setLeafLocalOpacity(leaf, patch.opacity);
    }
}
