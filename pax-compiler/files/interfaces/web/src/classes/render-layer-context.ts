import {Layer} from "./layer";
import type { CanvasPool } from "./canvas-pool";
import {ObjectManager} from "../pools/object-manager";
import {ARRAY, DIV, LAYER} from "../pools/supported-objects";

import { CLIPPING_CONTAINER, NATIVE_LEAF_CLASS, SCROLLER_CONTAINER } from "../utils/constants";
import { affineMultiply, invertAffineCoeffs } from "../utils/helpers";
import {NATIVE_SURFACE, NATIVE_SURFACE_INVERSE} from './native-placement';
import type { NativeMaskEntry } from "./messages/native-mask-update-patch";
import type { LayerCanvasPlan } from "./surface-host-policy";
import { PreparedMaskImage } from "./prepared-mask-image";
import { NativeMaskRasterizer } from "./native-mask-rasterizer";

const SVG_NS = "http://www.w3.org/2000/svg";

// Connected moves can preserve focus, selection and embedded browsing state.
// Initial attachments still use appendChild; older browsers lack atomic moves.
function movePreservingState(parent: Element, child: Element) {
    let reference: ChildNode | null = null;
    if (child.parentElement && parent.contains(child)) {
        // A control promoted out of a Frame/Scroller belongs beside its old
        // branch in DOM traversal. Appending it would put it after later fields.
        let branch = child;
        let hasFollowingSibling = false;
        while (branch.parentElement && branch.parentElement !== parent) {
            hasFollowingSibling ||= branch.nextElementSibling != null;
            branch = branch.parentElement;
        }
        reference = hasFollowingSibling ? branch : branch.nextSibling;
    }
    const destination = parent as Element & { moveBefore?: (node: Node, reference: Node | null) => void };
    if (destination.moveBefore && child.isConnected && parent.isConnected
        && child.ownerDocument === parent.ownerDocument) {
        destination.moveBefore(child, reference);
    } else if (reference) {
        parent.insertBefore(child, reference);
    } else {
        parent.appendChild(child);
    }
}

export class RenderLayerManager {
    private layers?: Layer[];
    // Private WebGPU surfaces follow the incoming engine topology. The native
    // overlays in layers follow the topology currently displayed by the browser.
    private preparationLayers: Layer[] = [];
    private canvasOwners?: readonly (number | null)[];

    setCanvasOwners(owners: readonly (number | null)[]) {
        this.canvasOwners = owners;
    }

    private canvasMap?: Map<string, HTMLCanvasElement>;
    private canvasPool?: CanvasPool;
    public parent?: Element;
    private objectManager: ObjectManager;
    private containers: Map<number, Container>;
    private parentFrameHosts: Map<number, Element>;
    private scrollerIslandHosts: Map<number, ScrollerIslandHosts>;
    private layerIslandOwners: Map<number, number>;
    private pendingLayerIslandClaims: Map<number, number>;
    private effects: SvgEffectManager;
    private maskImages = new Map<HTMLElement, PreparedMaskImage>();
    private maskRasterizer?: NativeMaskRasterizer;
    private maskPixelRatio = 1;
    private mediaMagnification = new WeakMap<HTMLElement, number>();

    constructor(objectManager: ObjectManager) {
        this.objectManager = objectManager;
        this.containers = new Map();
        this.parentFrameHosts = new Map();
        this.scrollerIslandHosts = new Map();
        this.layerIslandOwners = new Map();
        this.pendingLayerIslandClaims = new Map();
        this.effects = new SvgEffectManager();
    }

    attach(
        parent: Element,
        canvasMap: Map<string, HTMLCanvasElement>,
        canvasPool?: CanvasPool,
    ) {
        this.layers = this.objectManager.getFromPool(ARRAY);
        this.parent = parent;
        this.canvasMap = canvasMap;
        this.canvasPool = canvasPool;
        this.effects.attach(parent);
        this.growTo(0);
    }

    growTo(newRenderLayerId: number) {
        let renderLayerCount = newRenderLayerId + 1;
        if(this.layers!.length < renderLayerCount) {
            for(let i = this.layers!.length; i < renderLayerCount; i++) {
                let newLayer: Layer = this.objectManager.getFromPool(LAYER, this.objectManager);
                newLayer.build(
                    this.parent!,
                    i,
                    this.canvasMap!,
                    this.canvasPool,
                );
                this.layers!.push(newLayer);
                this.applyPendingLayerIslandClaim(i);
            }
        }
    }

    shrinkTo(layerCount: number){
        if(this.layers === undefined){
            return
        }
        // Rust publishes `ShrinkLayersTo` as the exact number of logical render layers that should
        // be alive, not the maximum retained layer id. Layer sizing is driven by this message alone,
        // so handle both growth and shrinkage here.
        if (layerCount > 0) {
            this.growTo(layerCount - 1);
        }
        while (this.layers.length > layerCount) {
            let i = this.layers.length - 1;
            this.layerIslandOwners.delete(i);
            this.objectManager.returnToPool(LAYER, this.layers[i]);
            this.layers.pop();
        }
    }

    addElement(
        element: HTMLElement,
        parent_container: number | undefined,
        renderLayerId: number,
    ) {
        this.growTo(renderLayerId);
        let ownershipChanged = false;
        if (parent_container != null) {
            ownershipChanged = this.claimLayerForParentFrame(renderLayerId, parent_container);
        }
        let attach_point = this.getOrCreateContainer(parent_container, renderLayerId);
        if (element.parentElement !== attach_point) {
            movePreservingState(attach_point, element);
        }
        refreshLeafOpacities(element);
        return ownershipChanged;
    }

    updateElementMask(
        element: HTMLElement,
        id: number,
        entries: NativeMaskEntry[],
        sizeX: number | undefined,
        sizeY: number | undefined,
    ) {
        let maskWidth = sizeX ?? 0;
        let maskHeight = sizeY ?? 0;
        const rasterFallback = requiresWebkitSvgReferenceFallback();
        if (!rasterFallback) this.effects.updateMask(id, entries, maskWidth, maskHeight);
        if (
            entries.length === 0
            || !Number.isFinite(maskWidth)
            || !Number.isFinite(maskHeight)
            || maskWidth <= 0
            || maskHeight <= 0
        ) {
            this.releaseMaskImage(element);
            element.classList.remove(MASKED_NATIVE_LEAF_CLASS);
            clearMaskStyles(element);
            refreshLeafOpacities(element);
            return;
        }

        // The retained SVG definition was updated above. Moving a cutout
        // should not detach the mask from a live backdrop-filter layer.
        const maskValue = `url("#${nativeMaskId(id)}")`;
        if (!rasterFallback && element.style.maskImage === maskValue
            && element.classList.contains(MASKED_NATIVE_LEAF_CLASS)) return;

        element.classList.add(MASKED_NATIVE_LEAF_CLASS);
        if (rasterFallback) {
            let image = this.maskImages.get(element);
            if (!image) {
                this.maskRasterizer ??= new NativeMaskRasterizer();
                image = new PreparedMaskImage(element, this.maskRasterizer.prepare, element.classList.contains(SCROLLER_CONTAINER));
                this.maskImages.set(element, image);
            }
            image.update(entries, maskWidth, maskHeight, this.maskDensity(element));
        } else {
            applyMaskStyles(element, maskValue);
        }
        refreshLeafOpacities(element);
    }

    removeElementMask(element: HTMLElement, id: number) {
        this.mediaMagnification.delete(element);
        this.releaseMaskImage(element);
        this.effects.updateMask(id, [], 0, 0);
        element.classList.remove(MASKED_NATIVE_LEAF_CLASS);
        clearMaskStyles(element);
    }

    updatePageMaskViewport(id: number, y: number | undefined) {
        this.effects.updatePageMaskViewport(id, y);
    }

    private releaseMaskImage(element: HTMLElement) {
        this.maskImages.get(element)?.dispose();
        this.maskImages.delete(element);
    }

    disposeMaskImages() {
        this.maskImages.forEach(image => image.dispose());
        this.maskImages.clear();
        this.mediaMagnification = new WeakMap();
        this.maskRasterizer?.dispose();
        this.maskRasterizer = undefined;
    }

    // A named CSS canvas belongs to its source document. Freeze the pixels
    // before the async clone can race a recycled name, then patch only the clone.
    snapshotMasks(target: HTMLElement) {
        const images = new Map<string, string>();
        this.maskImages.forEach((mask, leaf) => {
            if (!target.contains(leaf)) return;
            const image = mask.snapshotCanvas();
            if (image) images.set(...image);
        });
        return (clone: HTMLElement) => {
            if (!images.size) return;
            clone.querySelectorAll<HTMLElement>('.' + MASKED_NATIVE_LEAF_CLASS).forEach(leaf => {
                const image = leaf.style.webkitMaskImage || leaf.style.maskImage;
                if (!image) return;
                for (const [name, png] of images) {
                    if (!image.includes(name)) continue;
                    leaf.style.webkitMaskImage = image.replace(name, png);
                    break;
                }
            });
        };
    }

    updateMaskPixelRatio(scale: number) {
        if (this.maskPixelRatio === scale) return;
        this.maskPixelRatio = scale;
        this.maskImages.forEach((image, element) => image.setPixelRatio(this.maskDensity(element)));
    }

    // A large image or video can occupy just a small part of the viewport.
    // Rasterizing at source density can push a moving mask into the async path.
    // Round up to stable tiers so a smooth zoom does not resize it every tick.
    private maskDensity(element: HTMLElement) {
        const factor = this.mediaMagnification.get(element);
        if (factor === undefined) return this.maskPixelRatio;
        return Math.min(this.maskPixelRatio, Math.max(1, Math.ceil(4 * factor * this.maskPixelRatio) / 4));
    }

    updateMediaMaskTransform(element: HTMLElement, transform: number[]) {
        if (!requiresWebkitSvgReferenceFallback()) return;
        const previous = this.maskDensity(element);
        // The largest singular value bounds stretch in every direction, even
        // under shear. A perspective projection has no single affine scale.
        const [a, b, c, d] = transform;
        const stretch = transform.length === 6
            ? (Math.hypot(a + d, b - c) + Math.hypot(a - d, b + c)) / 2 : 1;
        if (stretch > 0 && stretch < 1) this.mediaMagnification.set(element, stretch);
        else this.mediaMagnification.delete(element);
        const image = this.maskImages.get(element);
        if (!image || previous === this.maskDensity(element)) return;
        // A mask patch later in this batch uses the new density immediately.
        // Wait until then to resize an unchanged shape so an obsolete bitmap
        // cannot get ahead of the moving mask in the preparation queue.
        queueMicrotask(() => {
            if (this.maskImages.get(element) === image) image.setPixelRatio(this.maskDensity(element));
        });
    }

    // If a div for the container referenced already exists, returns it. if not,
    // create it (and all non-existent parents)
    getOrCreateContainer(id: number | undefined, renderLayerId: number) {
        let layer = this.layers![renderLayerId]!.native!;
        if (id == undefined) {
            return layer;
        }

        let host = this.parentFrameHosts.get(id);
        if (host != null) {
            return host;
        }

        let elem = layer.querySelector(`[data-container-id="${id}"]`);
        if (elem != undefined) {
            return containerContent(elem as HTMLElement);
        }

        let container = this.containers.get(id);
        if (container == null) {
            throw new Error("something referenced a container that doesn't exist");
        }
        let new_container: HTMLDivElement = this.objectManager.getFromPool(DIV);
        new_container.dataset.containerId = id.toString();
        new_container.setAttribute("class", CLIPPING_CONTAINER);
        // A clip's world-space aperture and its scroller-local children have
        // distinct charts. This wrapper serves both box and SVG clip paths.
        const content = document.createElement('div');
        content.dataset.paxClipContent = 'true';
        content.style.position = 'absolute';
        content.style.left = '0';
        content.style.top = '0';
        content.style.width = '0';
        content.style.height = '0';
        content.style.transformOrigin = '0 0';
        new_container.appendChild(content);
        applyContainerStyles(
            new_container,
            container.clipPathValue(),
            container.clipPathData(),
            container.styles.width,
            container.styles.height,
            container.styles.opacity,
            container.styles,
        );

        let parent_container = this.getOrCreateContainer(container.parentFrame, renderLayerId);
        parent_container.appendChild(new_container);
        return content;
    }

    addContainer(id: number, parentId: number | undefined) {
        this.containers.set(id, new Container(id, parentId));
    }

    registerParentFrameHost(id: number, host: Element) {
        this.parentFrameHosts.set(id, host);
    }

    registerScrollerIslandHosts(id: number, canvasHost: Element, nativeHost: Element) {
        const previous = this.scrollerIslandHosts.get(id);
        if (previous?.nativeHost !== nativeHost && previous?.nativeHost instanceof HTMLElement) {
            previous.nativeHost.style.willChange = "";
        }
        if (nativeHost instanceof HTMLElement) {
            // WebKit can composite accelerated canvas siblings above this host
            // despite their lower z-index. Promote the island's native wrapper,
            // not its leaves: projected text must still rerasterize as it scales.
            nativeHost.style.willChange = "transform";
        }
        this.scrollerIslandHosts.set(id, { canvasHost, nativeHost });
        let ownershipChanged = false;
        this.pendingLayerIslandClaims.forEach((ownerId, layerId) => {
            if (ownerId === id) {
                ownershipChanged = this.applyPendingLayerIslandClaim(layerId) || ownershipChanged;
            }
        });
        return ownershipChanged;
    }

    claimLayerForScrollerIsland(layerId: number, scrollerId: number) {
        if (layerId === 0) {
            // The root layer stays on the top-level surface stack. Reparenting it into a
            // browser-owned scroller host couples the app viewport to that host and can create DOM
            // cycles with the root native overlay.
            return false;
        }
        this.pendingLayerIslandClaims.set(layerId, scrollerId);
        const layer = this.layers?.[layerId];
        if (layer) {
            layer.setIslandOnly(true);
            if (!this.scrollerIslandHosts.get(scrollerId)) {
                layer.detachCanvases();
            }
        }
        return this.applyPendingLayerIslandClaim(layerId);
    }

    private applyPendingLayerIslandClaim(layerId: number) {
        let scrollerId = this.pendingLayerIslandClaims.get(layerId);
        if (scrollerId == null) {
            return false;
        }
        let island = this.scrollerIslandHosts.get(scrollerId);
        let layer = this.layers?.[layerId];
        if (layer) {
            layer.setIslandOnly(true);
        }
        if (island == null || layer == null) {
            layer?.detachCanvases();
            return false;
        }
        let existingOwner = this.layerIslandOwners.get(layerId);
        if (existingOwner === scrollerId) {
            this.pendingLayerIslandClaims.delete(layerId);
            return false;
        }
        // `content_layer_id` is published directly by Rust for browser-owned scroller islands.
        // Treat that explicit claim as authoritative even if provisional parent-frame routing
        // attached the layer elsewhere first; message ordering can otherwise leave nested canvas
        // layers stranded outside their intended host.
        layer.attachToParents(island.canvasHost, island.nativeHost);
        layer.setCanvasZIndex("0");
        if (layer.native) {
            layer.native.style.zIndex = "1";
        }
        this.layerIslandOwners.set(layerId, scrollerId);
        this.pendingLayerIslandClaims.delete(layerId);
        return true;
    }

    unregisterParentFrameHost(id: number, host?: Element) {
        let current = this.parentFrameHosts.get(id);
        if (current == null) {
            return;
        }
        if (host == null || current === host) {
            this.parentFrameHosts.delete(id);
        }
    }

    unregisterScrollerIslandHosts(
        id: number,
        canvasHost?: Element,
        nativeHost?: Element,
    ) {
        let current = this.scrollerIslandHosts.get(id);
        if (current == null) {
            return false;
        }
        if (
            (canvasHost != null && current.canvasHost !== canvasHost)
            || (nativeHost != null && current.nativeHost !== nativeHost)
        ) {
            return false;
        }
        if (current.nativeHost instanceof HTMLElement) {
            current.nativeHost.style.willChange = "";
        }
        this.scrollerIslandHosts.delete(id);
        let ownershipChanged = false;
        this.layerIslandOwners.forEach((ownerId, layerId) => {
            if (ownerId !== id) {
                return;
            }
            let layer = this.layers?.[layerId];
            if (layer == null || this.parent == null) {
                this.layerIslandOwners.delete(layerId);
                return;
            }
            layer.setIslandOnly(true);
            layer.attachToParents(this.parent, this.parent);
            layer.setCanvasZIndex(String(layerId * 2));
            if (layer.native) {
                layer.native.style.zIndex = String(layerId * 2 + 1);
            }
            this.layerIslandOwners.delete(layerId);
            ownershipChanged = true;
        });
        return ownershipChanged;
    }

    estimateScrollerIslandOwnedLayers(id: number, fallbackLayerId?: number) {
        let layerIds: number[] = [];
        this.layerIslandOwners.forEach((ownerId, layerId) => {
            if (ownerId === id) {
                layerIds.push(layerId);
            }
        });
        if (layerIds.length === 0 && fallbackLayerId != null) {
            layerIds.push(fallbackLayerId);
        }
        layerIds.sort((left, right) => left - right);
        return layerIds;
    }

    updateContainer(id: number, styles: Partial<ContainerStyle>) {
        let container = this.containers.get(id);
        if (container == null) {
            throw new Error("tried to update non existent container");
        }
        const previousClip = container.clipPathData();
        const previousClipValue = container.clipPathValue();
        const sizeChanged = (styles.width != null && styles.width !== container.styles.width)
            || (styles.height != null && styles.height !== container.styles.height);
        const opacityChanged = styles.opacity != null && styles.opacity !== container.styles.opacity;
        const shapeChanged = (styles.clipIsRect != null && styles.clipIsRect !== container.styles.clipIsRect)
            || (styles.borderRadius != null && styles.borderRadius !== container.styles.borderRadius);
        const chartChanged = styles.transformScroller !== undefined
            && styles.transformScroller !== container.styles.transformScroller;
        container.update(styles);
        const clip = container.clipPathData();
        // World-space frame movement does not change native leaf opacity.
        // Unclipped frames need no DOM work at all for a transform-only patch.
        if (clip === previousClip && previousClipValue === container.clipPathValue()
            && !opacityChanged && !shapeChanged && !chartChanged && !(clip && sizeChanged)) return;
        if (clip !== previousClip) this.effects.updateClipPath(container.clipPathId(), clip);
        this.applyContainerClipPath(id, opacityChanged);
    }

    updateContainerParent(id: number, new_parent_id: number | undefined) {
        const container = this.containers.get(id);
        if (container == null) {
            throw new Error(`Container with id ${id} does not exist`);
        }

        container.parentFrame = new_parent_id;

        this.layers!.forEach((layer, layerIndex) => {
            const currentElement = layer.native!.querySelector(`[data-container-id="${id}"]`) as HTMLElement;
            if (currentElement) {
                const newParentElement = this.getOrCreateContainer(new_parent_id, layerIndex);
                if (currentElement.parentElement !== newParentElement) {
                    movePreservingState(newParentElement, currentElement);
                    refreshLeafOpacities(currentElement);
                }
            }
        });
    }

    removeContainer(id: number) {
        let container = this.containers.get(id);
        if (container == null) {
            throw new Error(`tried to delete non-existent container with id ${id}`);
        }
        this.containers.delete(id);
        this.effects.updateClipPath(container.clipPathId(), undefined);
        let existing_layer_instantiations = document.querySelectorAll(`[data-container-id="${id}"]`);
        existing_layer_instantiations.forEach((elem, _key, _parent) => {
            let parent = elem.parentElement;
            const content = containerContent(elem as HTMLElement);
            if (content.children.length > 0) {
                throw new Error(`tried to remove container width id ${id} while children still present`);
            }
            parent!.removeChild(elem);
            if (content !== elem) elem.removeChild(content);
            this.objectManager.returnToPool(DIV, elem);
        })
    }

    detachCanvases() {
        for (const layer of this.layers ?? []) layer.detachCanvases();
        for (const layer of this.preparationLayers) layer.detachCanvases();
    }

    cleanUp(){
        for (const layer of this.preparationLayers ?? []) layer.detachCanvases();
        this.preparationLayers = [];
        this.canvasOwners = undefined;
        this.disposeMaskImages();
        if(this.layers != undefined){
            this.layers.forEach((layer) => {
                this.objectManager.returnToPool(LAYER, layer);
            });
        }
        this.containers.clear();
        this.parentFrameHosts.clear();
        this.scrollerIslandHosts.forEach(({nativeHost}) => {
            if (nativeHost instanceof HTMLElement) nativeHost.style.willChange = "";
        });
        this.scrollerIslandHosts.clear();
        this.layerIslandOwners.clear();
        this.pendingLayerIslandClaims.clear();
        this.effects.cleanUp();
        this.canvasMap = undefined;
        this.parent = undefined;
    }

    syncLayerCanvasLayouts(
        planProvider?: (layerId: number) => LayerCanvasPlan | null | undefined,
        onRetired?: (layerIds: number[]) => void,
    ) {
        const retired: number[] = [];
        let layers = this.layers ?? [];
        if (this.canvasOwners) {
            layers = this.preparationLayers;
            while (layers.length > this.canvasOwners.length) {
                const layer = layers.pop()!;
                layer.detachCanvases();
                retired.push(layers.length);
            }
            this.canvasOwners.forEach((owner, id) => {
                let layer = layers[id];
                if (!layer) {
                    layer = new Layer(this.objectManager);
                    layer.buildCanvases(id, this.canvasMap!, this.canvasPool);
                    layer.setCanvasZIndex("0");
                    layers.push(layer);
                }
                const host = id === 0 ? this.parent : owner == null ? undefined
                    : this.scrollerIslandHosts.get(owner)?.canvasHost;
                if (layer.setCanvasParent(host, owner)) retired.push(id);
            });
        }
        layers.forEach((layer, layerId) => {
            let plan = planProvider ? planProvider(layerId) ?? undefined : undefined;
            layer.setCanvasPlan(plan);
            if (layer.retireUnusedCanvases()) {
                retired.push(layerId);
            }
        });
        // Release the renderer's ownership before checkout, not merely the DOM
        // assignment. In-flight initializers remain leased until they complete.
        if (retired.length > 0) {
            onRetired?.(retired);
        }
        const work: {priority: number; install: () => void}[] = [];
        [...layers]
            .sort((a, b) => a.canvasLayoutPriority() - b.canvasLayoutPriority())
            .forEach(layer => layer.syncCanvasLayout((priority, install) => work.push({priority, install})));
        work.sort((a, b) => a.priority - b.priority).forEach(item => item.install());
    }

    layerIds(): number[] {
        return (this.layers ?? []).map((_layer, id) => id);
    }

    setRootPageScrollMode(active: boolean) {
        let rootNative = this.layers?.[0]?.native;
        if (rootNative == null) {
            return;
        }
        if (active) {
            // Root page-scroll delegation needs the browser to account for overflow that extends
            // past the initial viewport-sized overlay. Relax paint containment only for the root
            // native overlay while this mode is active so nested overlays keep their tighter
            // containment defaults.
            rootNative.style.overflow = "visible";
        } else {
            rootNative.style.overflow = "";
        }
    }

    private applyContainerClipPath(id: number, opacityChanged: boolean) {
        let container = this.containers.get(id);
        if (container == null) {
            return;
        }
        let clipValue = container.clipPathValue();
        document
            .querySelectorAll(`[data-container-id="${id}"]`)
            .forEach((elem) =>
                {
                    applyContainerStyles(
                        elem as HTMLElement,
                        clipValue,
                        container.clipPathData(),
                        container.styles.width,
                        container.styles.height,
                        container.styles.opacity,
                        container.styles,
                    );
                    if (opacityChanged) refreshLeafOpacities(elem as HTMLElement);
                },
            );
    }

    private claimLayerForParentFrame(layerId: number, parentFrameId: number) {
        if (layerId === 0) {
            return false;
        }
        let layer = this.layers?.[layerId];
        // Non-root layers are dedicated to browser-owned scroller islands. Avoid routing them to
        // ancestor frame hosts; they should only attach once their owning scroller claims them.
        if (layer?.isIslandOnly()) {
            return false;
        }
        let ownerFrameId: number | undefined = parentFrameId;
        let island: ScrollerIslandHosts | undefined;
        while (ownerFrameId != null) {
            island = this.scrollerIslandHosts.get(ownerFrameId);
            if (island != null) {
                break;
            }
            ownerFrameId = this.containers.get(ownerFrameId)?.parentFrame;
        }
        if (island == null) {
            return false;
        }
        let existingOwner = this.layerIslandOwners.get(layerId);
        if (existingOwner === ownerFrameId) {
            return false;
        }
        if (existingOwner != null && existingOwner !== ownerFrameId) {
            return false;
        }
        if (layer == null) {
            return false;
        }
        layer.setIslandOnly(true);
        // Keep layer ownership scoped to descendant content layers only. The root layer stays on
        // the top-level surface stack, while nested island layers move into the browser-owned
        // canvas/native hosts that correspond to their parent frame.
        layer.attachToParents(island.canvasHost, island.nativeHost);
        layer.setCanvasZIndex("0");
        if (layer.native) {
            layer.native.style.zIndex = "1";
        }
        this.layerIslandOwners.set(layerId, ownerFrameId!);
        return true;
    }
}

type ScrollerIslandHosts = {
    canvasHost: Element;
    nativeHost: Element;
};

class Container {
    id: number;
    parentFrame: number | undefined;
    styles: ContainerStyle;
    private clipConfigured = false;

    constructor(id: number, parentId: number | undefined) {
        this.parentFrame = parentId;
        this.styles = new ContainerStyle();
        this.id = id;
    }

    update(patch: Partial<ContainerStyle>) {
        // FrameCreate installs no SVG definition. A first clip at the origin
        // can have the same path as the zero-sized placeholder.
        if (patch.clipContent != null) this.clipConfigured = true;
        this.styles = {...this.styles, ...patch};
    }

    clipPathId() {
        return `pax-container-clip-${this.id}`;
    }

    clipPathValue() {
        // Bootstrap can yield after creating the wrapper but before FrameUpdate.
        if (!this.clipConfigured) return "inset(50%)";
        if (!this.styles.clipContent) {
            return "none";
        }
        return `url(#${this.clipPathId()})`;
    }

    clipPathData() {
        if (!this.clipConfigured || !this.styles.clipContent) {
            return undefined;
        }
        if (this.styles.clipPath && this.styles.clipPath.length > 0) {
            return this.styles.clipPath;
        }
        return getRectClipPathData(this.styles.width!, this.styles.height!, this.styles.transform!);
    }

}

type SvgClip = {definition: SVGClipPathElement, path: SVGPathElement};
type MaskSlot = {path: SVGPathElement, root: SVGElement, clips: (SvgClip & {group: SVGGElement})[]};
type SvgMask = {mask: SVGMaskElement, backdrop: SVGRectElement, slots: MaskSlot[], page?: SVGGElement};

class SvgEffectManager {
    // Positional slots are adapter resources, not geometric identities. A membership
    // change updates their values; stable entries (especially opacity-only patches)
    // retain path/group objects without changing the cross-platform wire format.
    private maskEntries = new Map<number, SvgMask>();
    private pageMaskId?: number;
    private pageY = 0;

    private containerClips = new Map<string, SvgClip>();

    private setAttribute(element: SVGElement, name: string, value: string) {
        if (element.getAttribute(name) !== value) element.setAttribute(name, value);
    }

    private root?: SVGSVGElement;
    private defs?: SVGDefsElement;

    attach(parent: Element) {
        this.root = document.createElementNS(SVG_NS, "svg");
        this.root.setAttribute("width", "0");
        this.root.setAttribute("height", "0");
        this.root.setAttribute("aria-hidden", "true");
        this.root.style.position = "absolute";
        this.root.style.width = "0";
        this.root.style.height = "0";
        this.root.style.pointerEvents = "none";

        this.defs = document.createElementNS(SVG_NS, "defs");
        this.root.appendChild(this.defs);
        parent.appendChild(this.root);
    }

    updateClipPath(id: string, pathData: string | undefined) {
        if (!this.defs) {
            return;
        }

        // An empty clip intersects to nothing. Removing its definition would
        // leave a dangling SVG reference, which browsers can treat as no clip.
        let clip = this.containerClips.get(id);
        if (pathData == null) {
            clip?.definition.remove();
            this.containerClips.delete(id);
            return;
        }
        if (!clip) {
            clip = this.createClip(id);
            this.containerClips.set(id, clip);
        }
        this.setAttribute(clip.path, "d", pathData);
    }

    updatePageMaskViewport(id: number, y: number | undefined) {
        // An occluder can appear after the page has already scrolled.
        this.pageMaskId = y === undefined ? undefined : id;
        this.pageY = y ?? 0;
        const state = this.maskEntries.get(id);
        if (state) this.positionPageMask(state);
    }

    private positionPageMask(state: SvgMask) {
        // The leaf moves with the document. Move the viewport-sized mask and
        // all its clipped paths together, without a document-sized raster.
        if (!state.page) {
            if (this.pageY === 0) return;
            state.page = document.createElementNS(SVG_NS, "g");
            state.page.appendChild(state.backdrop);
            for (const slot of state.slots) state.page.appendChild(slot.root);
            state.mask.appendChild(state.page);
        }
        this.setAttribute(state.mask, "y", String(this.pageY));
        this.setAttribute(state.page, "transform", `translate(0 ${this.pageY})`);
    }

    updateMask(id: number, entries: NativeMaskEntry[], sizeX: number, sizeY: number) {
        if (!this.defs) {
            return;
        }

        let state = this.maskEntries.get(id);
        if (!entries.length || !Number.isFinite(sizeX) || !Number.isFinite(sizeY) || sizeX <= 0 || sizeY <= 0) {
            if (state) {
                for (const slot of state.slots) this.removeSlotClips(slot);
                state.mask.remove();
                this.maskEntries.delete(id);
            }
            return;
        }

        if (!state) {
            const mask = document.createElementNS(SVG_NS, "mask");
            mask.setAttribute("id", nativeMaskId(id));
            mask.setAttribute("maskUnits", "userSpaceOnUse");
            mask.setAttribute("maskContentUnits", "userSpaceOnUse");
            mask.setAttribute("mask-type", "luminance");
            const backdrop = document.createElementNS(SVG_NS, "rect");
            backdrop.dataset.role = "backdrop";
            backdrop.setAttribute("fill", "white");
            mask.appendChild(backdrop);
            this.defs.appendChild(mask);
            mask.setAttribute("x", "0");
            mask.setAttribute("y", "0");
            backdrop.setAttribute("x", "0");
            backdrop.setAttribute("y", "0");
            state = {mask, backdrop, slots: []};
            this.maskEntries.set(id, state);
            if (id === this.pageMaskId) this.positionPageMask(state);
        }
        const {mask, backdrop, slots} = state;
        const content = state.page ?? mask;
        for (const element of [mask, backdrop]) {
            this.setAttribute(element, "width", String(sizeX));
            this.setAttribute(element, "height", String(sizeY));
        }

        entries.forEach((entry, index) => {
            let slot = slots[index];
            if (!slot) {
                const path = document.createElementNS(SVG_NS, "path");
                path.setAttribute("fill", "black");
                slot = {path, root: path, clips: []};
                slots.push(slot);
            }
            this.setAttribute(slot.path, "d", entry.path);
            this.setAttribute(slot.path, "fill-opacity", String(entry.opacity ?? 1));
            if (slot.clips.length !== entry.clips.length) {
                slot.root.remove();
                while (slot.clips.length > entry.clips.length) {
                    slot.clips.pop()!.definition.remove();
                }
                slot.root = slot.clips.length ? slot.clips[slot.clips.length - 1].group : slot.path;
                for (let i = slot.clips.length; i < entry.clips.length; i++) {
                    const clipId = nativeMaskClipId(id, index, i);
                    const clip = this.createClip(clipId);
                    const group = document.createElementNS(SVG_NS, "g");
                    group.setAttribute("clip-path", `url(#${clipId})`);
                    group.appendChild(slot.root);
                    slot.clips.push({...clip, group});
                    slot.root = group;
                }
            }
            // Definitions are indexed from the innermost wrapper outwards.
            for (let i = 0; i < slot.clips.length; i++) {
                this.setAttribute(slot.clips[i].path, "d", entry.clips[entry.clips.length - 1 - i]);
            }
            if (content.children[index + 1] !== slot.root) content.appendChild(slot.root);
        });
        while (slots.length > entries.length) {
            const slot = slots.pop()!;
            this.removeSlotClips(slot);
            slot.root.remove();
        }
    }

    private removeSlotClips(slot: MaskSlot) {
        for (const clip of slot.clips) clip.definition.remove();
        slot.clips.length = 0;
    }

    cleanUp() {
        this.root?.remove();
        this.root = undefined;
        this.defs = undefined;
        this.maskEntries.clear();
        this.pageMaskId = undefined;
        this.pageY = 0;
        this.containerClips.clear();
    }

    private createClip(id: string): SvgClip {
        const definition = document.createElementNS(SVG_NS, "clipPath");
        definition.setAttribute("id", id);
        definition.setAttribute("clipPathUnits", "userSpaceOnUse");
        const path = document.createElementNS(SVG_NS, "path");
        definition.appendChild(path);
        this.defs!.appendChild(definition);
        return {definition, path};
    }


}

const MASKED_NATIVE_LEAF_CLASS = "masked-native-leaf";

function nativeMaskId(id: number) {
    return `pax-native-mask-${id}`;
}

function nativeMaskClipPrefix(id: number) {
    return `pax-native-mask-${id}-clip-`;
}

function nativeMaskClipId(id: number, entryIndex: number, clipIndex: number) {
    return `${nativeMaskClipPrefix(id)}${entryIndex}-${clipIndex}`;
}

function clearContainerClipStyles(element: HTMLElement) {
    element.style.clipPath = "";
    (element.style as any).webkitClipPath = "";
    element.style.width = "";
    element.style.height = "";
    element.style.transform = "";
    element.style.transformOrigin = "";
    element.style.overflow = "";
    element.style.borderRadius = "";
    delete element.dataset.paxClipMode;
    const content = containerContent(element);
    if (content !== element) content.style.transform = "";
    element.style.maskImage = "";
    element.style.maskRepeat = "";
    element.style.maskPosition = "";
    element.style.maskSize = "";
    (element.style as any).webkitMaskImage = "";
    (element.style as any).webkitMaskRepeat = "";
    (element.style as any).webkitMaskPosition = "";
    (element.style as any).webkitMaskSize = "";
}

function applyContainerClipPath(
    element: HTMLElement,
    value: string,
    pathData: string | undefined,
    width: number,
    height: number,
) {
    clearContainerClipStyles(element);
    if (value === "none") {
        element.style.clipPath = "none";
        (element.style as any).webkitClipPath = "none";
        return;
    }
    if (
        requiresWebkitSvgReferenceFallback()
        && pathData
        && Number.isFinite(width)
        && Number.isFinite(height)
        && width > 0
        && height > 0
    ) {
        let maskSize = webkitSvgClipImageSize(pathData, width, height);
        element.style.width = `${maskSize.width}px`;
        element.style.height = `${maskSize.height}px`;
        (element.style as any).webkitMaskImage = buildWebkitSvgClipImageValue(
            pathData,
            maskSize.width,
            maskSize.height,
        );
        (element.style as any).webkitMaskRepeat = "no-repeat";
        (element.style as any).webkitMaskPosition = "0px 0px";
        (element.style as any).webkitMaskSize = `${maskSize.width}px ${maskSize.height}px`;
        return;
    }

    element.style.clipPath = value;
    (element.style as any).webkitClipPath = value;
}

function applyContainerStyles(
    element: HTMLElement,
    clipPath: string,
    pathData: string | undefined,
    width: number,
    height: number,
    opacity: number,
    styles: ContainerStyle,
) {
    // Clip wrappers intentionally have no layout box on Chromium. Preserve
    // conservative path bounds for scheduler visibility instead of treating
    // the wrapper's zero-sized DOM rect as the clipping region.
    const bounds = pathData ? svgPathDataBounds(pathData) : undefined;
    if (bounds) element.dataset.clipBounds = JSON.stringify(bounds);
    else delete element.dataset.clipBounds;
    const inverse = nativeFrameBoxInverse(styles);
    if (inverse && nativeFrameBoxEnabled()) {
        // The aperture and children share the owning Scroller's chart. Legacy
        // world apertures compensate at this boundary without adding a layer.
        clearContainerClipStyles(element);
        delete element.dataset.clipBounds; // the sized DOM box supplies its bounds
        element.style.width = `${width}px`;
        element.style.height = `${height}px`;
        element.style.transformOrigin = '0 0';
        const local = styles.transformScroller != null;
        element.style.transform = `${local ? '' : NATIVE_SURFACE_INVERSE + ' '}matrix(${styles.transform.join(',')})`;
        element.style.overflow = 'clip'; // not a new scroll container
        element.style.borderRadius = `${Math.max(0, Math.min(styles.borderRadius, width / 2, height / 2))}px`;
        containerContent(element).style.transform = `matrix(${inverse.join(',')})${local ? '' : ' ' + NATIVE_SURFACE}`;
        element.dataset.paxClipMode = 'box';
    } else {
        applyContainerClipPath(element, clipPath, pathData, width, height);
        if (pathData && styles.transformScroller == null) {
            // SVG/mask apertures are also authored in world coordinates. Only
            // clipped frames need compensation; an unclipped frame stays a
            // non-stacking wrapper, preserving interleaved native z-order.
            element.style.transformOrigin = '0 0';
            element.style.transform = NATIVE_SURFACE_INVERSE;
            containerContent(element).style.transform = NATIVE_SURFACE;
        }
        element.dataset.paxClipMode = 'svg';
    }
    element.dataset.paxContainerOpacity = `${opacity}`;
    element.style.opacity = "1";
}

function containerContent(element: HTMLElement): HTMLElement {
    const first = element.firstElementChild as HTMLElement | null;
    return first?.dataset.paxClipContent ? first : element;
}

// Explicit shape metadata is essential: a Mask's arbitrary path can have the
// same bounds as a Frame and must never silently become a rectangular clip.
export function nativeFrameBoxInverse(styles: ContainerStyle): number[] | undefined {
    // The box optimization is affine-only. A perspective Frame's aperture may
    // be cut by the camera's near/far planes; retain its engine-projected SVG
    // outline instead of substituting the full, uncut local rectangle.
    if (styles.transform.length !== 6
        || !styles.clipContent || !styles.clipIsRect || styles.width <= 0 || styles.height <= 0
        || ![styles.width, styles.height, styles.borderRadius, ...styles.transform].every(Number.isFinite)) return;
    return invertAffineCoeffs(styles.transform);
}

function nativeFrameBoxEnabled(): boolean {
    return typeof CSS !== 'undefined' && CSS.supports('overflow', 'clip');
}

export function setLeafLocalOpacity(element: HTMLElement, opacity: number) {
    element.dataset.paxLocalOpacity = `${opacity}`;
    applyEffectiveLeafOpacity(element);
}

function applyEffectiveLeafOpacity(element: HTMLElement) {
    let opacity = readOpacityValue(element.dataset.paxLocalOpacity, 1);
    let current = element.parentElement;
    while (current) {
        if (current.classList.contains(CLIPPING_CONTAINER)) {
            opacity *= readOpacityValue(
                (current as HTMLElement).dataset.paxContainerOpacity,
                1,
            );
        }
        current = current.parentElement;
    }
    element.style.opacity = `${Math.min(Math.max(opacity, 0), 1)}`;
}

function refreshLeafOpacities(root: ParentNode) {
    if (root instanceof HTMLElement && root.classList.contains(NATIVE_LEAF_CLASS)) {
        applyEffectiveLeafOpacity(root);
    }
    root.querySelectorAll?.(`.${NATIVE_LEAF_CLASS}`).forEach((leaf) => {
        applyEffectiveLeafOpacity(leaf as HTMLElement);
    });
}

function readOpacityValue(value: string | undefined, fallback: number) {
    if (value == null) {
        return fallback;
    }
    let parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function clearMaskStyles(element: HTMLElement) {
    element.style.maskImage = "";
    element.style.maskRepeat = "";
    element.style.maskPosition = "";
    element.style.maskSize = "";
    element.style.maskComposite = "";
    element.style.maskMode = "";
    (element.style as any).webkitMaskImage = "";
    (element.style as any).webkitMaskRepeat = "";
    (element.style as any).webkitMaskPosition = "";
    (element.style as any).webkitMaskSize = "";
    (element.style as any).webkitMaskComposite = "";
}

function applyMaskStyles(
    element: HTMLElement,
    fragmentMaskValue: string,
) {
    clearMaskStyles(element);

    // Blink resolves the SVG fragment reference correctly, and setting both the
    // prefixed and standard forms avoids browser differences around transformed
    // native leaves under mask composition.
    if (prefersWebkitMaskProperties()) {
        (element.style as any).webkitMaskImage = fragmentMaskValue;
        (element.style as any).webkitMaskRepeat = "no-repeat";
        (element.style as any).webkitMaskPosition = "0px 0px";
    }

    element.style.maskImage = fragmentMaskValue;
    element.style.maskRepeat = "no-repeat";
    element.style.maskPosition = "0px 0px";
}

function webkitSvgClipImageSize(pathData: string, fallbackWidth: number, fallbackHeight: number) {
    let bounds = svgPathDataBounds(pathData);
    return {
        width: Math.max(1, Math.ceil(Math.max(fallbackWidth, bounds?.right ?? 0))),
        height: Math.max(1, Math.ceil(Math.max(fallbackHeight, bounds?.bottom ?? 0))),
    };
}

function buildWebkitSvgClipImageValue(pathData: string, width: number, height: number) {
    let svg = [
        `<svg xmlns="${SVG_NS}" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">`,
        `<path d="${escapeSvgAttribute(pathData)}" fill="white"/>`,
        "</svg>",
    ].join("");
    return `url("data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}")`;
}

function svgPathDataBounds(pathData: string) {
    let values = pathData.match(/-?\d*\.?\d+(?:e[-+]?\d+)?/gi)?.map(Number) ?? [];
    let left = Number.POSITIVE_INFINITY;
    let top = Number.POSITIVE_INFINITY;
    let right = Number.NEGATIVE_INFINITY;
    let bottom = Number.NEGATIVE_INFINITY;
    for (let index = 0; index + 1 < values.length; index += 2) {
        let x = values[index];
        let y = values[index + 1];
        if (!Number.isFinite(x) || !Number.isFinite(y)) {
            continue;
        }
        left = Math.min(left, x);
        top = Math.min(top, y);
        right = Math.max(right, x);
        bottom = Math.max(bottom, y);
    }
    if (
        !Number.isFinite(left)
        || !Number.isFinite(top)
        || !Number.isFinite(right)
        || !Number.isFinite(bottom)
    ) {
        return undefined;
    }
    return { left, top, right, bottom };
}

function escapeSvgAttribute(value: string) {
    return value
        .replace(/&/g, "&amp;")
        .replace(/"/g, "&quot;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;");
}

function clampMaskOpacity(value: number | undefined) {
    let opacity = value ?? 1;
    return Number.isFinite(opacity) ? Math.max(0, Math.min(1, opacity)) : 1;
}

export function requiresWebkitSvgReferenceFallback() {
    if (typeof navigator === "undefined") {
        return false;
    }
    let userAgent = navigator.userAgent;
    let iOSWebKit =
        /iPad|iPhone|iPod/i.test(userAgent)
        || (/Macintosh/i.test(userAgent) && navigator.maxTouchPoints > 1);
    // A macOS WKWebView may omit the Safari product token. SVG reference
    // masks there also fail to cut out the foreground of a backdrop filter.
    let desktopWebKit =
        /Safari|Macintosh/i.test(userAgent)
        && !/Chrome|Chromium|CriOS|Edg|OPR|Firefox|FxiOS|Android/i.test(userAgent);
    return /AppleWebKit/i.test(userAgent)
        && (iOSWebKit || desktopWebKit);
}

function prefersWebkitMaskProperties() {
    if (typeof navigator === "undefined") {
        return false;
    }
    let userAgent = navigator.userAgent;
    return /AppleWebKit/i.test(userAgent) && !/Firefox/i.test(userAgent);
}

function getRectClipPathData(width: number, height: number, transform: number[]) {
    let point0 = affineMultiply([0, 0], transform);
    let point1 = affineMultiply([width, 0], transform);
    let point2 = affineMultiply([width, height], transform);
    let point3 = affineMultiply([0, height], transform);
    return `M${point0[0]},${point0[1]}L${point1[0]},${point1[1]}L${point2[0]},${point2[1]}L${point3[0]},${point3[1]}Z`;
}

export class ContainerStyle {
    clipContent: boolean;
    transform: number[];
    transformScroller?: number | null;
    width: number;
    height: number;
    opacity: number;
    borderRadius: number;
    clipPath?: string;
    clipIsRect = false;

    constructor() {
        this.clipContent = true;
        this.transform = [0, 0, 0, 0, 0, 0];
        this.width = 0;
        this.height = 0;
        this.opacity = 1;
        this.borderRadius = 0;
        this.clipPath = undefined;
    }
}
