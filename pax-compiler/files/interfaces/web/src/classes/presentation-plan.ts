// Keep the decision free of DOM reads, GPU calls and image ownership. The
// presenter samples in order so a failed probe cannot consume a later repair.
export function planCoverage(sealed: string, live: string | undefined, stale: boolean, allowRepair: boolean) {
    if (sealed === live && !stale) return 'check-fence';
    return allowRepair ? 'repair' : 'hold';
}

export function planSnapshot(required: boolean, lost: boolean, allowRepair: boolean,
    tile: {image?: unknown; gpuCopy?: boolean; error?: Error}) {
    if (lost) return !allowRepair ? 'hold' : required ? 'repair' : 'drop';
    if (!required) return 'continue';
    if (tile.error) return 'error';
    // null is a completed clear. A pending GPU copy still allows the
    // presenter to inspect the rest of the revision for lost images.
    if (tile.image !== undefined) return 'continue';
    return tile.gpuCopy ? 'wait-copy' : 'wait-image';
}

export type DemandState = 'assignment' | 'configuration' | 'submission' | 'displayed' | 'unknown'
    | 'superseded' | 'stale' | 'lost' | 'error' | 'snapshot' | 'copy' | 'clear' | 'image';

export function demandState(lease: {configured: boolean; submitted: boolean; displayed: boolean;
    newer: boolean} | undefined, tile?: {current: boolean; lost: boolean; failed: boolean;
    image: 'pending' | 'copy' | 'clear' | 'image'}): DemandState {
    if (!lease) return 'assignment';
    if (lease.newer) return 'superseded';
    if (tile && !tile.current) return 'stale';
    if (!lease.configured) return 'configuration';
    if (!lease.submitted) return 'submission';
    if (!tile) return lease.displayed ? 'displayed' : 'unknown';
    if (tile.lost) return 'lost';
    if (tile.failed) return 'error';
    return tile.image === 'pending' ? 'snapshot' : tile.image;
}

// A newly required warm surface can still owe geometry replay. Even a
// complete set of images is only an upper bound until the renderer certifies
// the entire sealed scene. Never use this observation to drive publication.
export function reviewScene(fence: 'absent' | 'pending' | 'complete', demand: readonly {state: DemandState}[],
    changed: boolean) {
    if (fence !== 'complete') return 'fence';
    if (changed) return 'changed';
    const blocker = demand.find(t => t.state !== 'displayed' && t.state !== 'image' && t.state !== 'clear');
    return blocker?.state ?? 'unverified-scene';
}
