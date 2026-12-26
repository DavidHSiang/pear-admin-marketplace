import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, truncateSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { cli, run, sha256 } from './market.mjs';

export function bundle(market, key = 'orchard', version = '0.1.0', limit = false) {
    const base = mkdtempSync(join(market.cwd, 'source-'));
    const options = { cwd: base, env: market.env };
    run(cli, ['plugin', 'init', key], options);
    const dir = join(base, key);
    const manifest = join(dir, 'plugin.toml');
    const original = readFileSync(manifest, 'utf8');
    assert.match(original, /standalone = true/);
    writeFileSync(manifest, original.replace('version = "0.1.0"', 'version = "' + version + '"'));
    run(cli, ['plugin', 'build'], { ...options, cwd: dir });
    const name = key + '-' + version + '.zip';
    let path = join(dir, 'dist', name);
    if (limit) {
        // Two stored files keep the ZIP exactly at the upload limit and each entry within 32 MiB.
        const files = ['plugin.toml', 'src/mod.rs', 'first.bin', 'second.bin'].map((file) => key + '/' + file);
        const parts = files.slice(-2).map((file) => join(base, file));
        for (const part of parts) writeFileSync(part, '');
        const pack = (out) => run('zip', ['-0', '-X', '-q', out, ...files], options);
        pack('empty.zip');
        const space = 64 * 1024 * 1024 - readFileSync(join(base, 'empty.zip')).length;
        truncateSync(parts[0], Math.floor(space / 2));
        truncateSync(parts[1], Math.ceil(space / 2));
        pack(name);
        path = join(base, name);
    }
    const bytes = readFileSync(path);
    if (limit) assert.equal(bytes.length, 64 * 1024 * 1024);
    return { key, version, name, path, bytes, sha: sha256(bytes) };
}
