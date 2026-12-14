export type NativeVideoPatch = {
    id: number;
    parent_frame?: number | null;
    z_index?: number;
    size_x?: number;
    size_y?: number;
    transform?: number[];
    opacity?: number;
    url?: string;
    poster?: string;
    fit?: 'cover' | 'contain' | 'fill';
    autoplay?: boolean;
    muted?: boolean;
    looping?: boolean;
    controls?: boolean;
    time?: number;
};

/** The browser decodes and presents video independently of the Pax frame loop. */
export class NativeVideo {
    private video = document.createElement('video');
    private autoplay = false;
    private controls = false;
    private looping = false;
    private time = -1;
    private lastSeek?: number;

    constructor(readonly leaf: HTMLElement) {
        const video = this.video;
        video.playsInline = true;
        video.preload = 'metadata';
        video.style.display = 'block';
        video.style.objectFit = 'contain';
        video.onloadedmetadata = video.ondurationchange = video.onseeked = this.seek;
        video.onplay = () => {
            if (this.time >= 0) video.pause();
        };
        // CSS masks clip pixels, but a decorative video must also pass input
        // through to the visible scroller or control under its bounding box.
        leaf.style.pointerEvents = 'none';
        leaf.appendChild(video);
    }

    update(patch: NativeVideoPatch) {
        const video = this.video;
        const wasScrubbing = this.time >= 0;
        if (patch.time != null) this.time = patch.time;
        const scrubbing = this.time >= 0;
        const modeChanged = scrubbing !== wasScrubbing;
        if (modeChanged) {
            this.lastSeek = undefined;
            video.preload = scrubbing ? 'auto' : 'metadata';
        }
        if (patch.controls != null || modeChanged) {
            this.controls = patch.controls ?? this.controls;
            video.controls = this.controls && !scrubbing;
            this.leaf.style.pointerEvents = video.controls ? 'auto' : 'none';
        }
        if (patch.looping != null || modeChanged) {
            this.looping = patch.looping ?? this.looping;
            video.loop = this.looping && !scrubbing;
        }
        if (patch.fit != null) video.style.objectFit = patch.fit;
        if (patch.poster != null) {
            if (patch.poster) video.setAttribute('poster', patch.poster);
            else video.removeAttribute('poster');
        }
        // Inline and muted playback must be configured before assigning src.
        if (patch.muted != null) video.defaultMuted = video.muted = patch.muted;
        this.autoplay = patch.autoplay ?? this.autoplay;
        const autoplay = this.autoplay && !scrubbing;
        const autoplayChanged = autoplay !== video.autoplay;
        if (autoplayChanged) video.autoplay = autoplay;
        if ((modeChanged || autoplayChanged) && !autoplay && !video.paused) video.pause();

        const sourceChanged = patch.url != null && patch.url !== (video.getAttribute('src') ?? '');
        if (sourceChanged) {
            this.lastSeek = undefined;
            // Like NativeImage, resolve through the host document's app base.
            if (patch.url) video.setAttribute('src', patch.url);
            else this.clearSource();
        } else if (patch.time != null && scrubbing) {
            this.seek();
        }
        if (autoplay && (sourceChanged || autoplayChanged) && video.hasAttribute('src')) {
            // Browser autoplay policy or a subsequent pause can reject play().
            void video.play().catch(() => {});
        }
    }

    // Let one decode finish before submitting the newest target. Repeated
    // currentTime writes can otherwise starve presentation during a fast scroll.
    private seek = () => {
        const video = this.video;
        if (this.time < 0 || !Number.isFinite(this.time) || !video.readyState || video.seeking) return;
        const target = Number.isFinite(video.duration) ? Math.min(this.time, video.duration) : this.time;
        // A first seek to zero must replace the poster with the first frame.
        // Compare requested values, since decoded timestamps can be rounded.
        if (target === this.lastSeek) return;
        this.lastSeek = target;
        video.currentTime = target;
    };

    private clearSource() {
        this.video.pause();
        this.video.removeAttribute('src');
        this.video.load();
    }

    dispose() {
        const video = this.video;
        video.onloadedmetadata = video.ondurationchange = video.onseeked = video.onplay = null;
        video.removeAttribute('poster');
        this.clearSource();
    }
}
