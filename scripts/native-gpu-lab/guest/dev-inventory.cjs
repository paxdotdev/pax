const fs = require('node:fs');
const { execFileSync } = require('node:child_process');
const path = require('node:path');
const imageRecipe = process.platform === 'win32' ? 'C:\\PaxGpuLab\\development.json' : '/opt/pax-lab/development.json';
const recipe = JSON.parse(fs.readFileSync(fs.existsSync(imageRecipe) ? imageRecipe : path.join(__dirname, '../pins/development.json'), 'utf8'));
const platform = process.platform === 'win32' ? 'windows' : process.platform;
if (!recipe[platform]) {
    throw new Error('Run the inventory in the Linux or Windows build environment');
}
const lane = recipe[platform];
const failures = [];
function read(exe, args) {
    try {
        return execFileSync(exe, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
    } catch (error) {
        failures.push({ command: exe, args, exit: error.status ?? error.code });
        return '';
    }
}
const rust = read('rustc', ['-Vv']);
const targets = read('rustup', ['target', 'list', '--installed']).split(/\s+/);
const cargoTools = read('cargo', ['install', '--list']);
const npm = read('bash', ['-c', 'npm --version']);
const versions = {
    platform, node: process.version, npm, rust, cargo: read('cargo', ['--version']),
    bash: read('bash', ['--version']).split('\n')[0],
    git: read('git', ['--version']), targets, cargoTools,
    driver: read('nvidia-smi', ['--query-gpu=driver_version', '--format=csv,noheader']),
};
const required = ['cargo', 'rustc', 'node', 'npm', 'wasm-pack', 'wasm-bindgen', 'wasm-split-cli'];
versions.paths = read('bash', ['-c', 'for tool do command -v "$tool" || exit 1; done', 'inventory', ...required]).split(/\r?\n/);
if (platform === 'linux') {
    versions.kernel = read('uname', ['-r']);
    versions.packages = read('dpkg-query', ['-W', '-f=${binary:Package}\t${Version}\t${db:Status-Status}\n', ...lane.native_packages]);
}
if (platform === 'windows') {
    const ps = (script) => read('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script]);
    versions.winAppRuntime = ps("(Get-AppxPackage -Name 'Microsoft.WindowsAppRuntime.1.8' | Where-Object Architecture -eq 'X64').PackageFullName");
    versions.visualStudio = read(path.join(process.env['ProgramFiles(x86)'], 'Microsoft Visual Studio', 'Installer', 'vswhere.exe'),
        ['-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-property', 'installationVersion']);
}
const mismatches = [];
function check(ok, name) { if (!ok) mismatches.push(name); }
check(versions.node === 'v' + recipe.node, 'Node');
check(npm === recipe.npm, 'npm');
check(rust.split(/\r?\n/).includes('release: ' + recipe.rust), 'Rust');
check(rust.split(/\r?\n/).includes('host: ' + lane.host_target), 'host target');
check(recipe.targets.every(t => targets.includes(t)), 'Rust targets');
check(versions.driver === lane.driver, 'NVIDIA driver');
if (platform === 'linux') {
    check(versions.kernel === lane.kernel, 'kernel');
    check(versions.packages.split('\n').every(line => line.endsWith('\tinstalled')), 'native packages');
}
if (platform === 'windows') {
    check(Boolean(versions.winAppRuntime), 'WinAppSDK 1.8 for current user');
    check(Boolean(versions.visualStudio), 'MSVC build tools');
}
for (const [name, version] of Object.entries(recipe.cargo_tools)) {
    const binary = name === 'wasm-bindgen-cli' ? 'wasm-bindgen' : name;
    if (lane.wasm_archives?.[binary]) {
        const observed = read(binary, ['--version']);
        versions[binary] = observed;
        check(observed === binary + ' ' + version, binary);
        continue;
    }
    check(cargoTools.split(/\r?\n/).includes(name + ' v' + version + ':'), name);
}
console.log(JSON.stringify({ observed: versions, mismatches, failures }, null, 2));
process.exitCode = mismatches.length || failures.length ? 1 : 0;
