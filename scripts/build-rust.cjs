const fs = require('node:fs');
const { execFileSync } = require('node:child_process');
const args = ['--edition', '2021', '--target', 'wasm32-unknown-unknown', '--crate-type', 'cdylib',
  '-C', 'opt-level=z', '-C', 'panic=abort', '-C', 'strip=symbols', 'rust/browser.rs', '-o', '-'];
const wasm = execFileSync('rustc', args);
new WebAssembly.Module(wasm);
fs.writeFileSync('main/browser.wasm.b64', wasm.toString('base64') + '\n');
console.log(wasm.length, 'bytes');
