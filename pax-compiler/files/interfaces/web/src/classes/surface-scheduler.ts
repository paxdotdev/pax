import type {SurfaceCanvasDescriptor, LayerCanvasPlan} from './surface-host-policy';

// The renderer recognizes this first positive rank as an optional first draw.
export const incomingFirstDrawRank = 1;

export type SurfaceRank = {
    // Visible, moving-ahead, reversal-near, retained-trailing, stationary-near, forward-reserve,
    // farther-preparation, outside-preparation, ready return. Ordering belongs to Rust.
    coverage: 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8;
    distance: number;
    retained: boolean;
    ready?: boolean;
};
export type SurfaceCandidate = {
    layerId: number;
    branch: number;
    surface: SurfaceCanvasDescriptor;
    rank: SurfaceRank;
    displayedCell?: HTMLCanvasElement;
};
export type SurfaceDenial = {id: string; reason: string};
export type SharedSurfaceDecision = {
    admitted: number[];
    // Indexed by admitted position, unlike candidate indices in displayOnly.
    redrawOrdinals?: number[];
    displayOnly?: number[];
    borrowed?: number[];
    incomingFirstDraw?: number | null;
    denied: [number, string][];
    ranks: SurfaceRank[];
    overloaded: boolean;
    backingPixels: number;
};

// Translation only: the shared Rust core owns ranking and admission. Preserve
// its order and attach the original descriptors without a browser policy fork.
export function materializeSurfaceSchedule(candidates: SurfaceCandidate[], decision: SharedSurfaceDecision) {
    candidates.forEach((c, i) => {c.rank = decision.ranks[i];});
    const admitted = decision.admitted.map(i => candidates[i]);
    const denied: SurfaceDenial[] = decision.denied.map(([i, reason]) => ({id: candidates[i].surface.id, reason}));
    const plans = new Map<number, LayerCanvasPlan>();
    const borrowed = new Set(decision.borrowed);
    const displayOnly = new Set(decision.displayOnly);
    const incoming = decision.incomingFirstDraw == null ? undefined : candidates[decision.incomingFirstDraw];
    admitted.forEach((candidate, priority) => {
        // A return bitmap counts against admission even without a render target.
        if (displayOnly.has(decision.admitted[priority])) return;
        const plan = plans.get(candidate.layerId) ?? {layerId: candidate.layerId, active: true, surfaces: []};
        // The replay ordinal can change without reordering DOM installation.
        const redraw = decision.redrawOrdinals?.[priority] ?? priority;
        plan.surfaces.push({...candidate.surface,
            borrowedScratch: borrowed.has(decision.admitted[priority]),
            // Existing replay batching uses <= 0 for visible coverage.
            replayPriority: candidate.rank.coverage === 0 ? redraw - admitted.length
                : candidate === incoming ? incomingFirstDrawRank : priority + incomingFirstDrawRank + 1});
        plans.set(candidate.layerId, plan);
    });
    return {plans, admitted, denied, overloaded: decision.overloaded, backingPixels: decision.backingPixels};
}
