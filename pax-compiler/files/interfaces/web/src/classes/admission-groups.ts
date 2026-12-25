import type {PaxChassisWeb} from '../types/pax-chassis-web';

export interface GroupResources {
    admissionNode(id: number): HTMLElement | undefined;
    admitFocus?(id: number): void;
    firstContentState(id: number): 'ready' | 'text' | 'image' | 'missing';
}

/** A group can measure while hidden. Its native visibility changes in the
 * same publication as its canvas image and the captured hit geometry. */
export class AdmissionGroups {
    private parked = new Map<number, {node: HTMLElement; inert: boolean}>();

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

    snapshot(messages: any[]): Uint32Array {
        const ids = new Set(this.parked.keys());
        for (const message of messages) {
            const patch = message[Object.keys(message)[0]];
            if (typeof patch?.id === 'number') ids.add(patch.id);
        }
        return this.chassis.hidden_native_group_members(Uint32Array.from(ids));
    }

    dispose() {
        this.restore(new Set(), false);
    }

    publish(hidden: Iterable<number>) {
        this.restore(new Set(hidden), true);
    }

    private restore(pending: Set<number>, allowFocus: boolean) {
        let released: number[] | undefined;
        for (const [id, state] of this.parked) {
            if (pending.has(id) && this.resources.admissionNode(id) === state.node) continue;
            state.node.removeAttribute('data-pax-group-parked');
            if (!state.inert) state.node.inert = false;
            if (allowFocus && this.resources.admissionNode(id) === state.node) (released ??= []).push(id);
            this.parked.delete(id);
        }
        for (const id of pending) {
            const node = this.resources.admissionNode(id);
            if (!node || this.parked.has(id)) continue;
            this.parked.set(id, {node, inert: node.inert});
            node.setAttribute('data-pax-group-parked', '');
            node.inert = true;
        }
        // A focused control can precede its frame in the patch stream. Restore
        // the entire group's interaction state before dispatching focus.
        released?.forEach(id => this.resources.admitFocus?.(id));
    }

}
