export type CompositorSurfacePatch = {
    id: number;
    parent_frame?: number | null;
    z_index?: number;
    size_x?: number;
    size_y?: number;
    transform?: number[];
    opacity?: number;
    corner_radius?: number;
    effect?: {
        blur: number;
        saturation: number;
        tint: [number, number, number, number];
        edge_light?: number;
        displacement?: Displacement | null;
    };
};

type Displacement = {width: number; height: number; scale: number; rg: Uint8Array};

const SVG = 'http://www.w3.org/2000/svg';
let nextFilter = 0;

// Parsing url() does not guarantee SVG backdrop sampling (WebKit bug 245510).
// Other engines retain the CSS filter chain, including on iOS Chrome.
function canDisplace() {
    return /Chrom(?:e|ium)\//.test(navigator.userAgent)
        && typeof SVGFEDisplacementMapElement !== 'undefined'
        && typeof SVGFEImageElement !== 'undefined'
        && typeof CSS !== 'undefined' && CSS.supports('backdrop-filter', 'url("#pax")');
}

// Equal lenses can reuse their encoded image while keeping independent
// SVG placement and lifetime. Retain one field per document, never a scene.
const lastField = new WeakMap<Document, {width: number; height: number; rg: Uint8Array; url: string}>();

function sameBytes(a: Uint8Array, b: Uint8Array) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
    return true;
}

// Only the offset field crosses the bridge. The browser supplies backdrop
// pixels at composition time, even during asynchronous native scrolling.
function encodeField(doc: Document, {width, height, rg}: Displacement) {
    if (width <= 0 || height <= 0 || rg.length !== 2 * width * height) return;
    const last = lastField.get(doc);
    if (last && last.width === width && last.height === height && sameBytes(last.rg, rg)) return last.url;
    const canvas = doc.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext('2d');
    if (!context) return;
    const pixels = context.createImageData(width, height);
    for (let i = 0; i < rg.length; i += 2) {
        pixels.data[2 * i] = rg[i];
        pixels.data[2 * i + 1] = rg[i + 1];
        pixels.data[2 * i + 3] = 255;
    }
    context.putImageData(pixels, 0, 0);
    const url = canvas.toDataURL();
    if (url === 'data:,') return;
    // The message can be a view into a larger, transient buffer.
    lastField.set(doc, {width, height, rg: rg.slice(), url});
    return url;
}

function createFilter(leaf: HTMLElement) {
    const doc = leaf.ownerDocument;
    const svg = doc.createElementNS(SVG, 'svg');
    svg.style.position = 'absolute';
    svg.setAttribute('width', '0');
    svg.setAttribute('height', '0');
    const filter = doc.createElementNS(SVG, 'filter');
    // Two independent mounts can have the same Pax node id.
    do { filter.id = 'pax-backdrop-' + ++nextFilter; } while (doc.getElementById(filter.id));
    filter.setAttribute('color-interpolation-filters', 'sRGB');
    filter.setAttribute('x', '0');
    filter.setAttribute('y', '0');
    filter.setAttribute('width', '100%');
    filter.setAttribute('height', '100%');
    const image = doc.createElementNS(SVG, 'feImage');
    image.setAttribute('x', '0');
    image.setAttribute('y', '0');
    image.setAttribute('preserveAspectRatio', 'none');
    image.setAttribute('result', 'field');
    const map = doc.createElementNS(SVG, 'feDisplacementMap');
    map.setAttribute('in', 'SourceGraphic');
    map.setAttribute('in2', 'field');
    map.setAttribute('xChannelSelector', 'R');
    map.setAttribute('yChannelSelector', 'G');
    filter.append(image, map);
    svg.appendChild(filter);
    leaf.appendChild(svg);
    return {svg, filter, image, map};
}

// Tint the live, filtered pixels less at grazing incidence. Two background
// layers restore the requested alpha over the face without a second filter,
// mask or backdrop root. The opposing highlights approximate the two light
// directions of the GPU lens along straight sides and rounded ends.
function paintTint(style: CSSStyleDeclaration, {tint: [r, g, b, a], edge_light: light = 0}: NonNullable<CompositorSurfacePatch['effect']>) {
    const color = (alpha: number) => `rgba(${r * 255},${g * 255},${b * 255},${alpha})`;
    const edge = a * Math.max(0, 1 - 1.65 * light);
    style.backgroundColor = color(edge);
    style.boxSizing = light ? 'border-box' : '';
    style.padding = light ? '1px' : '';
    style.backgroundClip = light ? 'content-box, border-box' : '';
    if (light) {
        // face + edge * (1 - face) = a
        const face = color((a - edge) / (1 - edge));
        style.backgroundImage = `linear-gradient(${face},${face}), none`;
        style.boxShadow = [
            `inset 0 0 0 1px rgba(255,255,255,${0.64 * light})`,
            `inset 0.48px 0.88px 0 rgba(255,255,255,${0.36 * light})`,
            `inset -0.48px -0.88px 0 rgba(255,255,255,${0.24 * light})`,
        ].join(', ');
    } else {
        style.backgroundImage = '';
        style.boxShadow = '';
    }
}

export class CompositorSurface {
    private field?: ReturnType<typeof createFilter>;

    constructor(readonly leaf: HTMLElement) {
        leaf.style.pointerEvents = 'none';
        leaf.dataset.paxCompositor = '';
        leaf.setAttribute('aria-hidden', 'true');
    }

    update({corner_radius, effect, size_x, size_y}: CompositorSurfacePatch) {
        // Apply directly to the native leaf. A masked or translucent wrapper
        // would create a backdrop root that hides the layers behind this leaf.
        const {style, ownerDocument} = this.leaf;
        if (corner_radius != null) style.borderRadius = corner_radius + 'px';
        if (effect) {
            const {blur, saturation, displacement} = effect;
            if (displacement !== undefined) {
                const url = displacement && canDisplace() && encodeField(ownerDocument, displacement);
                if (url && displacement) {
                    const field = this.field ??= createFilter(this.leaf);
                    field.image.setAttribute('href', url);
                    field.map.setAttribute('scale', String(displacement.scale));
                } else {
                    this.field?.svg.remove();
                    this.field = undefined;
                }
            }
            // Refract the frosted backdrop, preserving the narrow bend at the rim.
            const lens = this.field ? `url("#${this.field.filter.id}") ` : '';
            const filter = `blur(${blur}px) ${lens}saturate(${saturation})`;
            paintTint(style, effect);
            style.setProperty('-webkit-backdrop-filter', filter);
            style.backdropFilter = filter;
        }
        if (this.field && (effect || size_x != null || size_y != null)) {
            // SVG user units follow the CSS box, independently of map density.
            this.field.image.setAttribute('width', style.width);
            this.field.image.setAttribute('height', style.height);
        }
    }
}
