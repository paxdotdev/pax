import type {PaxChassisWeb} from '../types/pax-chassis-web';

export interface GroupResources {
    admissionIds(): Iterable<number>;
    admissionNode(id: number): HTMLElement | undefined;
    admitFocus?(id: number): void;
    firstContentState(id: number): 'ready' | 'text' | 'image' | 'missing';
}

/** A group can measure while hidden. Its native visibility changes in the
 * same publication as its canvas image and the captured hit geometry. */
export class AdmissionGroups {
    private parked = new Map<number, {node: HTMLElement; inert: boolean; hidden: boolean}>();
    private focus?: HTMLElement;

    constructor(private chassis: PaxChassisWeb, private resources: GroupResources) {}

    advance(batches: any[][], releasedText?: ReadonlySet<number>) {
        const groups = this.chassis.ready_visible_groups();
        const candidates = releasedText
            ? groups.filter(([, , resources]) => resources.some(id => releasedText.has(id)))
            : groups;
        if (!candidates.length) return false;
        const updating = new Set<number>();
        for (const batch of batches) for (const m of batch) {
            const text = m.TextUpdate;
            if (m.TextCreate) updating.add(m.TextCreate.id);
            if (m.NativeImageCreate) updating.add(m.NativeImageCreate.id);
            if (text && (text.content != null || text.style != null || text.style_link != null ||
                text.wrap != null || text.markdown != null || text.measure_generation != null)) {
                updating.add(text.id);
            }
            if (m.NativeImageUpdate?.url != null) updating.add(m.NativeImageUpdate.id);
        }
        const deadline = performance.now() + 0.5;
        let changed = false;
        for (const [id, epoch, resources] of candidates) {
            const ready = resources.every(n => {
                if (updating.has(n)) return false;
                const state = this.resources.firstContentState(n);
                if (state === 'missing') {
                    throw new Error(`Pax group ${id} (publication ${epoch}) is waiting for native content ${n} with no element or pending create`);
                }
                return state === 'ready';
            });
            if (ready && this.chassis.open_visible_group(id, epoch)) {
                changed = true;
                if (performance.now() >= deadline) break;
            }
        }
        return changed;
    }

    snapshot(messages: any[]) {
        const ids = new Set(this.parked.keys());
        for (const message of messages) {
            const patch = message[Object.keys(message)[0]];
            if (typeof patch?.id === 'number') ids.add(patch.id);
        }
        const hidden = this.chassis.hidden_native_group_members(Uint32Array.from(ids));
        // A visible route can become inert without producing a single patch.
        // Only visit the full native pool while a boundary is blocking input.
        let inert: Uint32Array | undefined;
        if (this.chassis.has_inert_content?.()) {
            for (const id of this.resources.admissionIds()) ids.add(id);
            inert = this.chassis.inert_native_group_members(Uint32Array.from(ids));
        }
        return {hidden, inert};
    }

    dispose() {
        this.restore(new Set(), new Set(), false);
    }

    publish({hidden, inert}: {hidden: Iterable<number>; inert?: Iterable<number>}) {
        this.restore(new Set(hidden), new Set(inert), true);
    }

    private restore(hidden: Set<number>, pending: Set<number>, allowFocus: boolean) {
        for (const id of hidden) pending.add(id);
        let released: number[] | undefined;
        for (const [id, state] of this.parked) {
            if (pending.has(id) && this.resources.admissionNode(id) === state.node) {
                if (state.hidden !== hidden.has(id)) {
                    state.hidden = hidden.has(id);
                    state.node.toggleAttribute('data-pax-group-parked', state.hidden);
                }
                continue;
            }
            if (state.hidden) state.node.removeAttribute('data-pax-group-parked');
            if (!state.inert) state.node.inert = false;
            if (allowFocus && this.resources.admissionNode(id) === state.node) (released ??= []).push(id);
            this.parked.delete(id);
        }
        for (const id of pending) {
            const node = this.resources.admissionNode(id);
            if (!node || this.parked.has(id)) continue;
            this.parked.set(id, {node, inert: node.inert, hidden: hidden.has(id)});
            if (hidden.has(id)) node.setAttribute('data-pax-group-parked', '');
            const active = node.ownerDocument?.activeElement;
            if (active && node.contains(active)) this.focus = active as HTMLElement;
            node.inert = true;
        }
        // A focused control can precede its frame in the patch stream. Restore
        // the entire group's interaction state before dispatching focus.
        released?.forEach(id => this.resources.admitFocus?.(id));
        const focus = this.focus;
        if (focus && (!allowFocus || !focus.isConnected || !focus.closest('[inert]'))) {
            this.focus = undefined;
            if (allowFocus && focus.isConnected && focus.ownerDocument.activeElement === focus.ownerDocument.body) {
                focus.focus({preventScroll: true});
            }
        }
    }

}
