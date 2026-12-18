// macOS: node tests/process-sample.mjs <Discord PID> [seconds]
// Compare two otherwise similar calls, first with the plugin disabled, then enabled.
// Samples only aggregate CPU and RSS for the supplied PID. No files or network.
import { execFileSync } from "node:child_process";
import { setTimeout as sleep } from "node:timers/promises";

const pid = Number(process.argv[2]);
const seconds = Number(process.argv[3] ?? 60);
if (!Number.isSafeInteger(pid) || pid < 1 || !Number.isSafeInteger(seconds) || seconds < 1 || seconds > 3600) {
   throw new Error("Usage: node tests/process-sample.mjs <PID> [seconds from 1 to 3600]");
}

const cpu = [], rss = [];
for (let i = 0; i < seconds; i++) {
   if (i) await sleep(1000);
   const row = execFileSync("ps", ["-p", String(pid), "-o", "%cpu=", "-o", "rss="],
      { encoding: "utf8", env: { ...process.env, LC_ALL: "C" } });
   const [percent, kb] = row.trim().split(/\s+/).map(Number);
   if (!Number.isFinite(percent) || !Number.isFinite(kb)) throw new Error("Invalid ps sample");
   cpu.push(percent);
   rss.push(kb / 1024);
}

function summary(values) {
   const sorted = [...values].sort((a, b) => a - b);
   return {
      mean: +(values.reduce((a, b) => a + b, 0) / values.length).toFixed(2),
      p95: sorted[Math.ceil(sorted.length * 0.95) - 1],
      peak: sorted.at(-1),
   };
}
console.log(JSON.stringify({ samples: seconds, processCpuPercent: summary(cpu), residentMiB: summary(rss) }, null, 2));
