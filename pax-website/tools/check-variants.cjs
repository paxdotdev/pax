// Node ships both decoders. Limit output to the size of the matching module.
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {brotliDecompressSync, gunzipSync} = require('node:zlib');

const [directory, ...modules] = process.argv.slice(2);
for (const name of modules) {
    const raw = readFileSync(join(directory, name));
    for (const [suffix, decode] of [['.br', brotliDecompressSync], ['.gz', gunzipSync]]) {
        const file = join(directory, name + suffix);
        try {
            if (decode(readFileSync(file), {maxOutputLength: raw.length}).equals(raw)) continue;
        } catch {
            // Corrupt or oversized output also indicates a mismatched package.
        }
        console.error(`${file} does not decode to ${name}. Rebuild with --release --precompress.`);
        process.exit(1);
    }
}
