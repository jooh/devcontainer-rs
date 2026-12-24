const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

const { prepareNpmPackages } = require("./prepare-npm-packages");
const { resolveBinaryPackage } = require("../npm/launcher");
const runtimeConfig = require("../npm/runtime-config");

const VERSION = "1.2.3";

function mkTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function writeExecutable(filePath, contents) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, contents, "utf8");
  fs.chmodSync(filePath, 0o755);
}

function createArchive(archivePath, version, target) {
  const rootDir = mkTempDir("devcontainer-rs-archive-");
  const archiveRoot = path.join(rootDir, `devcontainer-${version}-${target}`);
  const binaryPath = path.join(archiveRoot, "devcontainer");
  writeExecutable(
    binaryPath,
    `#!/bin/sh\nprintf '%s\\n' 'devcontainer ${version} ${target}'\n`,
  );
  fs.mkdirSync(path.dirname(archivePath), { recursive: true });
  execFileSync("tar", ["-czf", archivePath, "-C", rootDir, path.basename(archiveRoot)]);
}

function npmPack(packageDir, outputDir) {
  const npmHome = mkTempDir("devcontainer-rs-npm-home-");
  execFileSync("npm", ["pack", packageDir, "--pack-destination", outputDir], {
    stdio: "inherit",
    env: {
      ...process.env,
      HOME: npmHome,
      npm_config_cache: path.join(npmHome, ".npm"),
    },
  });
}

function installAndRun(tempDir, dependencies, command, expectedOutput) {
  const npmHome = mkTempDir("devcontainer-rs-npm-home-");
  const packageJsonPath = path.join(tempDir, "package.json");
  fs.writeFileSync(
    packageJsonPath,
    JSON.stringify(
      {
        name: "devcontainer-rs-test-app",
        version: "0.0.0",
        private: true,
        dependencies,
      },
      null,
      2,
    ),
  );
  console.error(`Installing smoke-test dependencies in ${tempDir}`);
  execFileSync(
    "npm",
    [
      "install",
      "--ignore-scripts",
      "--omit=optional",
      "--no-audit",
      "--fund=false",
      "--offline",
    ],
    {
      cwd: tempDir,
      stdio: "inherit",
      env: {
        ...process.env,
        HOME: npmHome,
        npm_config_cache: path.join(npmHome, ".npm"),
      },
    },
  );
  console.error(`Running smoke-test command: ${command.join(" ")}`);
  const output = execFileSync(command[0], command.slice(1), {
    cwd: tempDir,
    encoding: "utf8",
    env: {
      ...process.env,
      HOME: npmHome,
      npm_config_cache: path.join(npmHome, ".npm"),
    },
  }).trim();
  assert.equal(output, expectedOutput);
}

function detectHostTarget(system = {}) {
  return resolveBinaryPackage(system);
}

/** Compile real consumers of the declarations installed from an npm tarball. */
function checkDockerCliTypes(installDir, packageName) {
  const root = path.resolve(__dirname, "..");
  const declarationPath = "dist/spec-shutdown/dockerCLITypes.d.ts";
  const installed = path.join(installDir, "node_modules", packageName);
  assert.equal(
    fs.readFileSync(path.join(installed, declarationPath), "utf8"),
    fs.readFileSync(path.join(root, "upstream/src/spec-shutdown/dockerCLITypes.ts"), "utf8"),
  );
  assert.equal(
    fs.readFileSync(path.join(installed, "UPSTREAM-LICENSE.txt"), "utf8"),
    fs.readFileSync(path.join(root, "upstream/LICENSE.txt"), "utf8"),
  );
  const consumer = path.join(installDir, "consumer.mts");
  const importPath = `${packageName}/dist/spec-shutdown/dockerCLITypes.js`;
  fs.writeFileSync(consumer, `
import type { DockerOptionName, DockerOptionValue, DockerJoinedOptionName, DockerConditionsOf, DockerInvocation, ContainerDetails, ImageDetails, DockerEvent } from "${importPath}";
type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
export const joined: Equal<DockerJoinedOptionName<'run'>, '--sig-proxy' | '--userns'> = true;
export const conditions: Equal<DockerConditionsOf<'events --format json'>, 'podman' | 'notWslc'> = true;
export const buildkit: Equal<DockerConditionsOf<'buildx build --load'>, 'buildkit'> = true;
export const unhandled: Exclude<DockerOptionName<'run'>, Exclude<DockerOptionName<'run'>, '--init'>> = '--init';
export const inspect: DockerOptionValue<'inspect', '--type'> = 'image';
export const invocation: DockerInvocation = { command: 'run', options: [['--init'], ['--sig-proxy', 'false']], image: 'image' };
export const container: ContainerDetails = { Id: 'c1', Created: '', State: { Status: 'running', StartedAt: '' }, Config: { User: 'root', Env: ['PATH=/bin'] as const, Labels: null }, NetworkSettings: { Ports: {} } };
export const image: ImageDetails = { Architecture: 'arm64', Os: 'linux', Config: { User: 'root', Env: null, Labels: null, Entrypoint: null, Cmd: ['sh'] as const } };
export const event: DockerEvent = { Action: 'start', id: 'c1' };
`);
  const compiler = require.resolve("typescript/bin/tsc", { paths: [path.join(root, "upstream")] });
  const compilerArgs = [compiler, "--strict", "--noEmit", "--module", "NodeNext", "--target", "es2022", consumer];
  execFileSync(process.execPath, compilerArgs, { cwd: installDir, stdio: "inherit" });
  fs.writeFileSync(consumer, `
import type { DockerOptionName, DockerOptionValue } from "${importPath}";
export const option: DockerOptionName<'run'> = '--not-an-option';
export const value: DockerOptionValue<'inspect', '--type'> = 'volume';
`);
  assert.throws(
    () => execFileSync(process.execPath, compilerArgs, { cwd: installDir, encoding: "utf8", stdio: "pipe" }),
    (error) => error.status === 2
      && error.stdout.includes("Type '\"--not-an-option\"' is not assignable")
      && error.stdout.includes("Type '\"volume\"' is not assignable"),
    "packed declarations must reject unknown options and fixed values",
  );
}

function main() {
  const artifactsDir = mkTempDir("devcontainer-rs-artifacts-");
  const outputDir = mkTempDir("devcontainer-rs-packages-");
  const packedDir = mkTempDir("devcontainer-rs-packed-");

  for (const target of Object.values(runtimeConfig.supportedTargets)) {
    createArchive(
      path.join(artifactsDir, `devcontainer-${target.triple}.tar.gz`),
      VERSION,
      target.target,
    );
  }

  const prepared = prepareNpmPackages({
    version: VERSION,
    artifactsDir,
    outputDir,
  });

  for (const packageDir of prepared.packageDirs) {
    npmPack(packageDir, packedDir);
  }

  const hostTarget = detectHostTarget();
  const nativeTarball = path.join(
    packedDir,
    `${hostTarget.packageSlug}-${VERSION}.tgz`,
  );
  const wrapperTarball = path.join(packedDir, `devcontainer-rs-${VERSION}.tgz`);
  const scopedWrapperTarball = path.join(
    packedDir,
    `devcontainer-rs-cli-${VERSION}.tgz`,
  );

  const wrapperInstallDir = mkTempDir("devcontainer-rs-install-");
  installAndRun(
    wrapperInstallDir,
    {
      "devcontainer-rs": `file:${wrapperTarball}`,
      [hostTarget.packageName]: `file:${nativeTarball}`,
    },
    ["npm", "exec", "--no", "--", "devcontainer-rs", "--version"],
    `devcontainer ${VERSION} ${hostTarget.target}`,
  );
  checkDockerCliTypes(wrapperInstallDir, "devcontainer-rs");

  const scopedInstallDir = mkTempDir("devcontainer-rs-install-scoped-");
  installAndRun(
    scopedInstallDir,
    {
      "@devcontainer-rs/cli": `file:${scopedWrapperTarball}`,
      [hostTarget.packageName]: `file:${nativeTarball}`,
    },
    [
      path.join(scopedInstallDir, "node_modules", ".bin", "devcontainer"),
      "--version",
    ],
    `devcontainer ${VERSION} ${hostTarget.target}`,
  );
  checkDockerCliTypes(scopedInstallDir, "@devcontainer-rs/cli");

  const directBinaryOutput = execFileSync(
    path.join(scopedInstallDir, "node_modules", ".bin", "devcontainer"),
    ["--version"],
    {
      encoding: "utf8",
    },
  ).trim();
  assert.equal(directBinaryOutput, `devcontainer ${VERSION} ${hostTarget.target}`);
}

if (require.main === module) {
  main();
}

module.exports = {
  detectHostTarget,
};
