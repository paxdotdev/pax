// A named native session is never a browser URL. Only the local development
// host may embed a preview root, on a separate origin from the host's API.
export function localPreview(session: string, host: Location): string | undefined {
    if (host.protocol !== "http:" || host.hostname !== "127.0.0.1") return;
    const match = /^http:\/\/127\.0\.0\.1:([1-9]\d{0,4})\/?$/.exec(session);
    if (!match || Number(match[1]) > 65535) return;
    const url = new URL(session);
    if (url.origin !== host.origin) return url.href;
}

export function createInlineFrame(): HTMLIFrameElement {
    const frame = document.createElement("iframe");
    frame.title = "Pax preview";
    frame.referrerPolicy = "no-referrer";
    // Preserve the guest's origin for its assets and reload connection.
    // No popups, downloads, or navigation of the host window.
    frame.sandbox.add("allow-scripts", "allow-same-origin");
    frame.style.display = "block";
    frame.style.border = "0";
    return frame;
}

export function presentInlineFrame(leaf: HTMLElement, url: string, passthrough: boolean) {
    const frame = leaf.firstElementChild as HTMLIFrameElement;
    // Assigning even the same src navigates again, losing live app state.
    if (frame.src !== url) frame.src = url;
    if (passthrough && leaf.ownerDocument.activeElement === frame) frame.blur();
    leaf.inert = passthrough;
    leaf.style.pointerEvents = passthrough ? "none" : "auto";
}
