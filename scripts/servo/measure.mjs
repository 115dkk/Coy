// measure.mjs <name> <folder> <command> [arguments...]: runs a command and writes down what it takes: <folder>/<name>.log has its output,
// <name>.csv a line for every second (free memory and free disk), and <name>.json the sum. It ends with the command's own code. The Servo
// experiment (.github/workflows/servo-spike.yml) uses it, because nobody has published what a build of the engine needs.
import { spawn } from 'node:child_process';
import { appendFileSync, createWriteStream, mkdirSync, statfsSync, writeFileSync } from 'node:fs';
import { freemem, totalmem } from 'node:os';
import { join } from 'node:path';

const [name, folder, command, ...args] = process.argv.slice(2);
mkdirSync(folder, { recursive: true });
const disks = process.platform === 'win32' ? ['C:\\', 'D:\\'] : ['/'];
const GB = 1024 ** 3;
const free = () =>
  disks.map((disk) => {
    const { bavail, bsize } = statfsSync(disk);
    return (bavail * bsize) / GB;
  });

const csv = join(folder, `${name}.csv`);
writeFileSync(csv, `seconds,freeMemoryGB,${disks.map((disk) => `free ${disk} GB`).join(',')}\n`);
const start = Date.now();
const before = free();
const least = { memory: freemem() / GB, disks: before.slice() };
const seconds = () => Math.round((Date.now() - start) / 1000);
const sample = () => {
  const [memory, now] = [freemem() / GB, free()];
  least.memory = Math.min(least.memory, memory);
  now.forEach((space, at) => {
    least.disks[at] = Math.min(least.disks[at], space);
  });
  appendFileSync(csv, `${[seconds(), memory.toFixed(2), ...now.map((space) => space.toFixed(2))].join(',')}\n`);
};

const log = createWriteStream(join(folder, `${name}.log`));
const child = spawn(command, args, { stdio: ['ignore', 'pipe', 'pipe'] });
for (const stream of [child.stdout, child.stderr]) {
  stream.on('data', (chunk) => {
    log.write(chunk);
    process.stdout.write(chunk);
  });
}
const timer = setInterval(sample, 1000);
child.on('error', (error) => {
  console.error(`${command} did not start: ${error.message}`);
  process.exitCode = 1;
});
child.on('close', (code) => {
  clearInterval(timer);
  sample();
  const sum = {
    name,
    code,
    seconds: seconds(),
    memoryGB: +(totalmem() / GB).toFixed(1),
    leastFreeMemoryGB: +least.memory.toFixed(2),
    disks: disks.map((disk, at) => ({
      disk,
      usedAtMostGB: +(before[at] - least.disks[at]).toFixed(2),
      leastFreeGB: +least.disks[at].toFixed(2),
    })),
  };
  writeFileSync(join(folder, `${name}.json`), `${JSON.stringify(sum, null, 2)}\n`);
  console.log(JSON.stringify(sum));
  process.exitCode = code ?? 1;
});
