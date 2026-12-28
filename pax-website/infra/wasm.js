// CloudFront Functions, JavaScript runtime 2.0. Associate with viewer request
// and viewer response on /_pax/releases/v2/*.wasm. Old releases have no variants.
function values(header) {
    return header ? (header.multiValue || [header]).map(item => item.value).join(',') : '';
}

function encoding(header) {
    const weights = {};
    const parts = values(header).toLowerCase().split(',');
    for (let i = 0; i < parts.length; i++) {
        const fields = parts[i].trim().split(';');
        const name = fields[0].trim();
        if (!['br', 'gzip', 'identity', '*'].includes(name)) continue;
        const q = fields.length === 2 && /^q\s*=\s*(0(?:\.\d{0,3})?|1(?:\.0{0,3})?)$/.exec(fields[1].trim());
        const weight = fields.length === 1 ? 1 : q ? Number(q[1]) : 0;
        // An explicit exclusion wins even if another field repeats the coding.
        weights[name] = Math.min(weights[name] === undefined ? 1 : weights[name], weight);
    }
    const other = weights['*'] || 0;
    const br = weights.br === undefined ? other : weights.br;
    const gzip = weights.gzip === undefined ? other : weights.gzip;
    if (weights.identity > Math.max(br, gzip)) return '';
    if (br > 0 && br >= gzip) return '.br';
    if (gzip > 0) return '.gz';
    if (weights.identity === 0 || (weights.identity === undefined && weights['*'] === 0)) return null;
    return '';
}

function handler(event) {
    const request = event.request;
    const response = event.response;
    if (!/^\/_pax\/releases\/v2\/[0-9a-f]{64}\/(?:pax-cartridge_bg|split_application|split_pax_[0-9]+|chunk_[0-9]+)\.wasm(?:\.(?:br|gz))?$/.test(request.uri)) {
        return response || request;
    }
    if (response) {
        const vary = values(response.headers.vary);
        if (!vary.split(',').some(field => ['*', 'accept-encoding'].includes(field.trim().toLowerCase()))) {
            response.headers.vary = {value: (vary ? vary + ', ' : '') + 'Accept-Encoding'};
        }
        return response;
    }
    if (!request.uri.endsWith('.wasm') || !['GET', 'HEAD'].includes(request.method)) return request;
    const suffix = encoding(request.headers['accept-encoding']);
    if (suffix === null) {
        return {statusCode: 406, headers: {vary: {value: 'Accept-Encoding'}, 'cache-control': {value: 'no-store'}}};
    }
    // Use distinct object keys before cache lookup. S3 owns Content-Encoding.
    request.uri += suffix;
    return request;
}
