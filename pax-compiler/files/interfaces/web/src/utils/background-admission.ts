import type {PaxChassisWeb} from '../types/pax-chassis-web';
import {sharedWorkBudget} from './shared-work-budget';

const framePeriod = 1000 / 120;
const mountAllowance = 2;
const heldCopyLimit = 8;
const scrollingCopyLimit = 12;
const pageSettleMs = 120;
const scrollWorkMs = 100;
const returnPauseMs = 250;
const desktopPauseMs = 300;
const returnExpiryMs = 1200;
const minimumSlack = 0.25;

function inputPending() {
    const nav = navigator as Navigator & {scheduling?: {isInputPending(options: {includeContinuous: boolean}): boolean}};
    return nav.scheduling?.isInputPending({includeContinuous: true}) ?? false;
}

/** A grant prepares detached work. The next foreground tick owns settlement
 * and presentation. Each posted continuation rechecks the original submission. */
export class BackgroundAdmission {
    private phase: 'prepared' | 'draining' | 'settling' | 'finished' = 'prepared';
    private input = false;
    private nearbyMountsPending = true;
    private inLoaderHeadroom = false;
    // Undefined until the route opts in. Zero marks release into the exit animation.
    private beforeExitDeadline?: number;
    private beforeExitAllowance?: number;
    private exitImagePending = false;
    private hasScrollInput = false;
    private pageMotionUntil?: number;
    private previouslyServed = -1;
    private ticks = 0;
    private lastGrantTick = 0;
    private readonly allowEarlyMounts: boolean;
    private readonly publishFirstBitmap: boolean;
    private missedScrollGrant = false;
    private foregroundLate = false;
    private lastSubmittedFence?: bigint;
    private immediatelyCompletedFence?: bigint;
    private heldPreparationMs = 0;
    private deadline = 0;
    private epoch = 0;
    private interrupt = 0;
    private readonly listeners = new AbortController();
    private readonly gestureHosts = new Set<number>();
    private gestureAt = -Infinity;
    private scrollWorkUntil = -Infinity;
    private returnMotionAt?: number;
    private returnHoverTick?: number;
    private firstRepaintUntil?: number;
    private readonly desktopRepaints: boolean;
    private readonly extendIdleMounts: boolean;
    readonly observeScrollMotion?: (id: number, dx: number, dy: number, delegated: boolean) => void;

    constructor(private chassis: PaxChassisWeb, root: Element,
        private runContinuation: (job: () => void) => void,
        private readonly gpuTileCopies = false) {
        chassis.prepare_background_mounting(performance.now());
        this.allowEarlyMounts = !gpuTileCopies && chassis.supports_early_scroll_mounts?.() === true;
        this.publishFirstBitmap = chassis.supports_first_bitmap_publication?.() === true;
        this.extendIdleMounts = chassis.supports_idle_mount_extension?.() === true;
        const extendScrollWork = chassis.supports_scroll_work_extension?.() === true;
        const canRepaint = chassis.supports_return_repaint?.() === true && !!chassis.submit_return_repaint;
        this.desktopRepaints = extendScrollWork && canRepaint;
        const keepStationaryHover = canRepaint && chassis.supports_stationary_hover_repaint?.() === true;
        // Desktop Safari follows the same measured gesture as Chrome, but
        // keeps its normal scroll budget and has no first-entry repaint.
        const followGesture = extendScrollWork || keepStationaryHover;
        const options = {capture: true, passive: true, signal: this.listeners.signal};
        let scrollIntentUntil = -Infinity;
        let consumingHost: number | undefined;
        let horizontal = false;
        const intent = (event: Event, x: number, y: number) => {
            if (!x && !y) return;
            this.gestureHosts.clear();
            let target: number | undefined;
            for (const el of event.composedPath()) {
                if (!(el instanceof HTMLElement) || !el.classList.contains('scroller-container')) continue;
                const id = el.closest('[pax_id]')?.getAttribute('pax_id');
                if (id == null) continue;
                const host = Number(id);
                target ??= host;
                if (this.hasScrollInput || this.phase !== 'draining') {
                    if (!followGesture && !(this.extendIdleMounts && this.phase === 'draining')) break;
                    // The next measured offset identifies the consuming ancestor.
                    // Avoid forcing layout on every subsequent wheel packet.
                    this.gestureHosts.add(host);
                    continue;
                }
                // Only a scroller on the gesture axis can wake interactive
                // grants. An orthogonally autoplaying shelf can share this path.
                const scroller = el.dataset.pageScrollDelegated === 'true'
                    ? el.ownerDocument.scrollingElement ?? el.ownerDocument.documentElement : el;
                const scrollable = Math.abs(x) > Math.abs(y)
                    ? scroller.scrollWidth > scroller.clientWidth : scroller.scrollHeight > scroller.clientHeight;
                if (scrollable) this.gestureHosts.add(host);
            }
            // Native offsets can arrive after this event. The engine resolves
            // consumption along the target's ancestry from those samples.
            this.gestureAt = performance.now();
            horizontal = Math.abs(x) > Math.abs(y);
            scrollIntentUntil = followGesture && this.input && !document.hidden && !(event as WheelEvent).ctrlKey
                ? this.gestureAt + scrollWorkMs : -Infinity;
            chassis.mount_scroll_intent(target, x, y);
        };
        root.addEventListener('wheel', e => {const w = e as WheelEvent; intent(e, w.deltaX, w.deltaY);}, options);
        if (followGesture) {
            // At a clamped page edge the shelf under the pointer might still
            // autoplay. Require movement on the gesture path and its axis.
            this.observeScrollMotion = (id, dx, dy, delegated) => {
                if (!canRepaint && scrollIntentUntil <= this.scrollWorkUntil) return;
                const consumed = Math.abs(horizontal ? dx : dy) > 0.1 && this.gestureHosts.has(id);
                if (extendScrollWork && consumed && scrollIntentUntil > this.scrollWorkUntil) this.scrollWorkUntil = scrollIntentUntil;
                if (!canRepaint || !this.input || document.hidden) return;
                // Page movement can continue outside the gesture path. For a
                // nested scroller follow only the consuming host through inertia.
                const page = delegated && (Math.abs(dx) > 0.1 || Math.abs(dy) > 0.1);
                if (!page && !consumed) return;
                const now = performance.now();
                if (page || scrollIntentUntil > now || (this.returnMotionAt !== undefined && consumingHost === id)) {
                    consumingHost = id;
                    this.returnMotionAt = now;
                }
            };
            root.ownerDocument.addEventListener('visibilitychange', () => {
                this.scrollWorkUntil = scrollIntentUntil = -Infinity;
                this.returnMotionAt = undefined;
                this.firstRepaintUntil = undefined;
            }, options);
        } else if (canRepaint) {
            // This observer follows measured motion through inertia and remains
            // active after mounting. Gesture intent alone cannot earn a repaint.
            this.observeScrollMotion = (id, dx, dy) => {
                if (this.input && !document.hidden && (Math.abs(dx) > 0.1 || Math.abs(dy) > 0.1)) {
                    this.returnMotionAt = performance.now();
                    // Keep the normal slice through native momentum. A shelf
                    // playing on its own must not restart a settled gesture.
                    if (this.extendIdleMounts && this.phase === 'draining' && this.hasScrollInput
                        && this.returnMotionAt - this.gestureAt < pageSettleMs
                        && this.gestureHosts.has(id) && Math.abs(horizontal ? dx : dy) > 0.1) {
                        this.gestureAt = this.returnMotionAt;
                    }
                }
            };
        }
        let touch: [number, number] | undefined;
        root.addEventListener('touchstart', e => {
            const t = (e as TouchEvent).touches[0];
            touch = t ? [t.clientX, t.clientY] : undefined;
        }, options);
        root.addEventListener('touchmove', e => {
            const t = (e as TouchEvent).touches[0];
            if (t && touch) { intent(e, touch[0] - t.clientX, touch[1] - t.clientY); touch = [t.clientX,t.clientY]; }
        }, options);
        for (const type of ['wheel','scroll','pointerdown','pointermove','pointerup','touchstart','touchmove','keydown','input','resize','visibilitychange']) {
            window.addEventListener(type, event => {
                this.interrupt++;
                // A native scroll event may follow the offset we already sampled.
                if (type === 'scroll' || this.returnMotionAt === undefined) return;
                // Safari can re-hit-test a stationary mouse after scrolling. Keep
                // the original pause, but let any resulting hover changes settle.
                const pointer = event as PointerEvent;
                if (keepStationaryHover && type === 'pointermove' && !document.hidden
                    && pointer.isTrusted && pointer.isPrimary && pointer.pointerType === 'mouse'
                    && pointer.buttons === 0 && pointer.movementX === 0 && pointer.movementY === 0) {
                    this.returnHoverTick = this.ticks;
                } else this.returnHoverTick = this.returnMotionAt = undefined;
            }, options);
        }
    }

    begin(): boolean {
        if (!this.chassis.begin_background_mounting()) return false;
        this.phase = 'draining';
        return true;
    }
    get mounting() {
        return this.phase === 'draining' || this.phase === 'settling';
    }
    get activeScroll() {
        return this.input && this.scrollWorkUntil > 0 && this.scrollWorkUntil > performance.now() && !document.hidden;
    }
    // Detached Firefox copies already overlap mounting. Extending their
    // draw time too can grow the pending set before the next settlement.
    get useScrollAllowance() { return this.activeScroll && !(this.gpuTileCopies && this.mounting); }
    get scrollingAfterMount() { return !this.mounting && this.activeScroll; }
    get preparingLoader() {
        return !this.input && this.phase === 'draining' && !document.hidden && !inputPending();
    }
    get canPrepareAfterSnapshot() {
        if (!this.input) return this.preparingLoader;
        return this.gpuTileCopies && (this.phase === 'draining' && this.hasScrollInput || this.scrollingAfterMount)
            && !document.hidden && !inputPending();
    }
    get canPublishFirst() {
        return this.publishFirstBitmap && this.input && !document.hidden && !inputPending();
    }
    get idleBeforeScroll() {
        return this.input && this.phase === 'draining' && !this.hasScrollInput && this.gestureAt === -Infinity;
    }
    // Only measured page offsets renew this window. First exposure of a
    // nested scroller still earns its normal grant, including autoplay.
    // Let idle mounting catch up as soon as the page comes to rest.
    observePageMotion() {
        if (this.input && this.phase === 'draining') this.pageMotionUntil = performance.now() + pageSettleMs;
    }
    // A wheel event can precede the first offset of a nested gesture.
    // The outer page's last movement alone cannot establish a pause.
    private get pageSettled() {
        return this.pageMotionUntil !== undefined &&
            performance.now() >= Math.max(this.pageMotionUntil, this.gestureAt + pageSettleMs);
    }
    // Moving a tick to a later task can miss this refresh's mount deadline.
    // Keep the loader and the initial viewport on their ordinary refresh.
    get canRetrySubmission() {
        if (this.phase === 'finished') return true;
        if (this.phase === 'prepared') return this.input; // No deferred tree at reveal.
        // A stationary page can still animate. Let desktop Chrome publish a
        // finished pose between refreshes, but give mounting the next normal
        // refresh if a tick has already gone by without a grant.
        if (this.desktopRepaints && this.phase === 'draining' && this.hasScrollInput &&
            this.pageSettled && !this.activeScroll && !inputPending()) {
            return this.previouslyServed !== -1 && this.ticks - this.lastGrantTick <= 1;
        }
        // The page's pause can outlast a whole gesture inside a nested
        // scroller. Use Chrome's measured motion without renewing a grant.
        return this.phase === 'draining' && this.hasScrollInput &&
            (this.pageMotionUntil === undefined || performance.now() < this.pageMotionUntil ||
                (this.desktopRepaints && this.activeScroll)) &&
            (this.previouslyServed === this.epoch || this.heldPreparationMs > 0);
    }
    enableInput() {
        if (!this.input && this.desktopRepaints) this.firstRepaintUntil = performance.now() + desktopPauseMs;
        this.input = true;
        this.exitImagePending = false;
    }
    get returnRepaintPending() { return this.firstRepaintUntil !== undefined || this.returnMotionAt !== undefined; }
    get loaderRepaintPending() {
        return this.exitImagePending || (this.beforeExitAllowance !== undefined
            && !!this.beforeExitDeadline && this.beforeExitDeadline > performance.now() && this.preparingLoader);
    }
    get followScrollEdge() {
        return this.desktopRepaints && this.returnMotionAt !== undefined
            && performance.now() - this.returnMotionAt < desktopPauseMs && !document.hidden && !inputPending();
    }
    afterPublication(recheckCoverage?: () => boolean) {
        if (document.hidden) return;
        if (!this.input) {
            // During the hold a settled scene can fill a cleared row. The
            // exit can use spare time for an image that missed that row.
            if (this.loaderRepaintPending && (!recheckCoverage || recheckCoverage())) {
                if (this.exitImagePending) {
                    if (sharedWorkBudget.remaining >= 1 && !inputPending() && !this.chassis.startup_input_pending() &&
                        sharedWorkBudget.run(1, () => this.chassis.submit_loader_repaint?.(this.epoch))) this.exitImagePending = false;
                } else this.chassis.submit_loader_repaint?.(this.epoch);
            }
            return;
        }
        const now = performance.now();
        if (this.firstRepaintUntil !== undefined && now >= this.firstRepaintUntil) this.firstRepaintUntil = undefined;
        const first = this.firstRepaintUntil !== undefined;
        if (!first) {
            const pause = this.desktopRepaints ? desktopPauseMs : returnPauseMs;
            if (this.returnMotionAt === undefined || now - this.returnMotionAt < pause) return;
            if (now - this.returnMotionAt >= returnExpiryMs) {
                this.returnHoverTick = this.returnMotionAt = undefined;
                return;
            }
            if (this.returnHoverTick !== undefined && (this.ticks === this.returnHoverTick
                || this.chassis.has_pending_properties() || !this.chassis.render_work_is_settled())) return;
        }
        const budget = first ? 3 : 1;
        if ((this.desktopRepaints ? this.slack() : sharedWorkBudget.remaining) < budget
            || inputPending() || this.chassis.startup_input_pending()
            || (this.desktopRepaints && this.chassis.can_prepare_incoming_surface())
            || (recheckCoverage && !recheckCoverage())) return;
        // A busy renderer can decline. Only an actual submission consumes
        // this pause, and a later ordinary publication is the only retry.
        if (sharedWorkBudget.run(budget, () => this.chassis.submit_return_repaint?.())) {
            if (first) this.firstRepaintUntil = undefined;
            else this.returnHoverTick = this.returnMotionAt = undefined;
        }
    }
    /** Programmatic movement updates demand without claiming an interactive grant. */
    observedScroll(id: number, foreground: boolean): boolean {
        if (!this.input || this.phase !== 'draining') return false;
        if (this.hasScrollInput) return true;
        if (foreground || (this.gestureHosts.has(id) && performance.now() - this.gestureAt <= 500)) {
            this.hasScrollInput = true;
        }
        return this.hasScrollInput;
    }
    frame(epoch: number, timestamp: number) {
        this.epoch = epoch;
        // A browser can deliver a scroll refresh after the first 120 Hz interval
        // has already elapsed. Use the remainder of the current interval. Fix
        // the deadline at entry so work in this callback cannot renew it.
        const delay = this.hasScrollInput ? Math.max(0, performance.now() - timestamp) : 0;
        this.deadline = timestamp + (1 + Math.floor(delay / framePeriod)) * framePeriod;
    }
    // Only a routed document can opt into extra mounting time. End that
    // allowance before the exit animation, even if mounting finishes early.
    prepareLoaderExit(deadline: number) {
        if (!deadline && this.beforeExitAllowance !== undefined) {
            this.exitImagePending = this.chassis.end_loader_preparation?.() === true;
            this.beforeExitAllowance = undefined;
        }
        this.beforeExitDeadline = deadline;
        return !this.input && this.phase === 'draining' && this.nearbyMountsPending
            && deadline > performance.now();
    }
    // Once the authored exit ends, only nearby work can justify holding input.
    prepareLoaderHandoff() {
        this.inLoaderHeadroom = true;
        return !this.input && this.phase === 'draining' && this.nearbyMountsPending;
    }
    prepareLoaderFrame() {
        if (!this.preparingLoader) return;
        if (this.beforeExitDeadline) {
            if (this.beforeExitDeadline - performance.now() <= minimumSlack || !this.chassis.admission_can_continue()) return;
            this.beforeExitAllowance ??= this.chassis.begin_loader_preparation(this.beforeExitDeadline - performance.now());
            const remaining = Math.min(this.beforeExitAllowance, this.beforeExitDeadline - performance.now());
            if (remaining <= minimumSlack) return;
            // The opted-in loader still covers this document. Keep the normal
            // render allowance available for settling and drawing each batch.
            this.nearbyMountsPending = this.chassis.service_loader_mounts(remaining, false, true);
            this.previouslyServed = this.epoch;
            return;
        }
        // On desktop Chrome a queue of incoming tiles can last the entire
        // fade. Their first draws need the content too. Share the current
        // refresh with mounting, using no more time than the host has left.
        const fading = this.beforeExitDeadline === 0 && !this.inLoaderHeadroom;
        if (fading && !this.desktopRepaints && this.chassis.can_prepare_incoming_surface()) return;
        const allowance = Math.min(fading && this.desktopRepaints ? 4 : mountAllowance,
            sharedWorkBudget.remaining);
        if (allowance <= minimumSlack || !this.chassis.admission_can_continue()) return;
        // The loader and main app share this refresh. Give the normal foreground
        // tick the resulting attachments to settle before it publishes anything.
        this.nearbyMountsPending = sharedWorkBudget.run(allowance,
            b => this.chassis.service_loader_mounts(b, this.inLoaderHeadroom, false));
        this.previouslyServed = this.epoch;
    }
    private slack() { return Math.min(sharedWorkBudget.remaining, this.deadline - performance.now()); }
    // A resting page can still have a long queue of cards to mount. Reuse
    // this refresh's unspent time without extending the frame or loader.
    private get mountSlice() {
        // During measured motion in desktop Chrome the same refresh also
        // has a scroll allowance. Keep a share for newly entering content.
        if (this.hasScrollInput && this.desktopRepaints && this.activeScroll) return 4;
        return this.extendIdleMounts && !document.hidden && this.pageSettled ? 4 : mountAllowance;
    }
    private grant(cap: number) {
        const allowance = Math.min(cap, this.slack());
        if (allowance <= minimumSlack) return false;
        this.previouslyServed = this.epoch;
        this.lastGrantTick = this.ticks;
        if (!sharedWorkBudget.run(allowance, b => this.chassis.service_background_mounts(b))) this.phase = 'settling';
        return this.phase === 'draining';
    }
    beforeTick(publishedFence?: bigint) {
        this.ticks++;
        this.missedScrollGrant = false;
        if (this.phase !== 'draining' || !this.input || this.previouslyServed === this.epoch || inputPending()) return;
        // A repair can cross refreshes before this tick settles the early mounts.
        if (this.allowEarlyMounts && this.heldPreparationMs > 0) return this.waitingForSubmission();
        // Once the previous pose is on screen, use a bounded slice to prepare
        // the resting viewport's neighbors before sampling the next animation.
        if (publishedFence !== undefined && publishedFence === this.immediatelyCompletedFence &&
            !this.hasScrollInput && !this.foregroundLate && !document.hidden &&
            this.chassis.admission_can_continue()) {
            this.grant(1);
            return;
        }
        if (!this.hasScrollInput && this.ticks - this.lastGrantTick < 8) return;
        if (!this.chassis.has_pending_properties() || this.chassis.admission_can_continue()) {
            // Keep a millisecond for drawing when extending a foreground
            // grant. A sealed submission can lend its entire remaining time.
            const cap = Math.min(this.mountSlice, Math.max(mountAllowance, sharedWorkBudget.remaining - 1));
            this.grant(this.hasScrollInput ? cap : 0.5);
            // Applying native updates can exhaust the deadline before any mounts run.
            this.missedScrollGrant = this.allowEarlyMounts && this.hasScrollInput && publishedFence !== undefined
                && this.previouslyServed !== this.epoch && this.heldPreparationMs === 0 && !document.hidden
                && sharedWorkBudget.remaining > minimumSlack && this.deadline - performance.now() <= minimumSlack;
        }
    }
    beforeSealedPublication(fence: bigint) {
        if (!this.missedScrollGrant) return;
        this.missedScrollGrant = false;
        // Give the next sealed pose one opportunity. An intervening grant already paid for this tick.
        if (this.lastGrantTick !== this.ticks && this.lastSubmittedFence === fence) this.waitingForSubmission();
    }
    afterTick(duration: number) {
        this.foregroundLate = duration >= framePeriod;
        this.heldPreparationMs = 0;
        if (this.phase === 'draining' && !this.chassis.admission_can_continue() &&
            this.chassis.background_counts().slice(3).every(count => count === 0) && !this.chassis.service_background_mounts(0)) {
            this.phase = 'settling';
        }
    }
    // A retained scene is independent of live attachments even before its
    // last submission has a fence. Both waits share one preparation allowance.
    // Charge actual time until the next tick settles the resulting effects.
    waitingForSubmission() {
        if (this.phase !== 'draining' || !this.input || !this.hasScrollInput ||
            document.hidden || this.previouslyServed === this.epoch || inputPending() ||
            !this.chassis.admission_can_continue()) return;
        // Firefox can spend several refreshes waiting on the same GPU copy.
        // During measured motion, use the ordinary refresh's remaining time
        // here. Polling and reversals cannot replenish the held scene's budget.
        const scrollingCopy = this.gpuTileCopies && this.activeScroll;
        const allowance = this.mountSlice;
        const heldLimit = scrollingCopy ? scrollingCopyLimit : this.gpuTileCopies ? heldCopyLimit : allowance;
        const slice = scrollingCopy ? sharedWorkBudget.remaining : allowance;
        const cap = Math.min(slice, heldLimit - this.heldPreparationMs, this.slack());
        if (cap <= minimumSlack) return;
        const start = performance.now();
        this.grant(cap);
        this.heldPreparationMs += performance.now() - start;
    }
    afterSubmission(fence: bigint | undefined, currentFence: () => bigint | undefined, retained = false) {
        const sameSubmission = fence === this.lastSubmittedFence;
        const alreadyServed = this.previouslyServed === this.epoch;
        this.lastSubmittedFence = fence;
        this.immediatelyCompletedFence = undefined;
        if (this.phase !== 'draining' || !this.input || document.hidden || fence === undefined || (alreadyServed && this.hasScrollInput) ||
            (!this.hasScrollInput && this.foregroundLate) || inputPending()) return;
        const complete = this.chassis.web_submission_complete(fence);
        // A fresh fence that finishes immediately offers no waiting time. Only
        // borrow after publication in that case, so a real GPU wait keeps its grant.
        if (complete && !sameSubmission) this.immediatelyCompletedFence = fence;
        if (alreadyServed) return;
        if (complete) {
            // The sealed frame reused finished pixels. Without active scroll input,
            // lend its remaining time only after foreground work had first service.
            if (!this.hasScrollInput && sameSubmission && this.slack() > minimumSlack && this.chassis.admission_can_continue()) {
                this.grant(mountAllowance);
            }
            return;
        }
        // Finishing a partial submission doesn't start a new scene. Count
        // the first grant too, even if the page settles during the wait.
        if (this.hasScrollInput && (retained || this.gpuTileCopies ||
            (this.extendIdleMounts && this.pageMotionUntil !== undefined) ||
            (this.desktopRepaints && this.activeScroll) ||
            (this.allowEarlyMounts && this.heldPreparationMs > 0))) {
            this.waitingForSubmission();
            return;
        }
        const epoch = this.epoch, tick = this.ticks, interrupt = this.interrupt;
        if (!this.grant(mountAllowance)) return;
        const next = () => {
            if (this.phase !== 'draining' || this.epoch !== epoch || this.ticks !== tick || this.interrupt !== interrupt ||
                document.hidden || currentFence() !== fence || inputPending() ||
                this.chassis.web_submission_complete(fence) || !this.chassis.admission_can_continue()) return;
            this.runContinuation(() => this.grant(0.75));
        };
        const tasks = (globalThis as typeof globalThis & {scheduler?: {postTask(f: () => void, options: {priority: string}): Promise<unknown>}}).scheduler;
        if (tasks) void tasks.postTask(next, {priority: 'background'});
        else setTimeout(next, 0);
    }
    finishIf(ready: () => boolean) {
        if (this.phase !== 'settling' || !ready()) return false;
        this.phase = 'finished';
        // Scroll intent still ranks optional tiles after the last mount.
        return true;
    }
    dispose() { this.input = false; this.phase = 'finished'; this.listeners.abort(); }
}
