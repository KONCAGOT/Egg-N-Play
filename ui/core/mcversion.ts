/** Compares Minecraft and loader versions: 1.7.10 < 1.21.11 < 26.1 < 26.4.1, and betas come before releases. */
export function compareVersions(a: string, b: string): number {
  const split = (v: string) => {
    const [main, ...rest] = v.split(/[-+]/);
    return { nums: main.split('.').map((n) => parseInt(n, 10) || 0), pre: rest.join('-') };
  };
  const x = split(a), y = split(b);
  for (let i = 0; i < Math.max(x.nums.length, y.nums.length); i++) {
    const d = (x.nums[i] ?? 0) - (y.nums[i] ?? 0);
    if (d) return Math.sign(d);
  }
  if (x.pre === y.pre) return 0;
  if (!x.pre) return 1;
  if (!y.pre) return -1;
  return Math.sign(x.pre.localeCompare(y.pre, 'en', { numeric: true }));
}
export const isRelease = (v: string) => /^\d+(\.\d+)+$/.test(v);
export const atLeast = (v: string, min: string) => isRelease(v) ? compareVersions(v, min) >= 0 : true;

/** Used only when Mojang's data for a version does not say which Java it needs. */
export function fallbackJava(mc: string): number {
  if (!isRelease(mc)) return 25;
  if (compareVersions(mc, '26.1') >= 0) return 25;
  if (compareVersions(mc, '1.20.5') >= 0) return 21;
  if (compareVersions(mc, '1.17') >= 0) return 17;
  return 8;
}

/** NeoForge 20.2.x is Minecraft 1.20.2, 21.1.x is 1.21.1, and since 26.1 the first three numbers are the game version. */
export function neoforgeToMc(v: string): string | null {
  if (/snapshot|craftmine|\+/.test(v)) return null;
  const m = /^(\d+)\.(\d+)\.(\d+)(?:\.(\d+))?/.exec(v);
  if (!m || m[1] === '0') return null;
  const major = Number(m[1]);
  if (major >= 26) return m[4] === undefined ? null : m[3] === '0' ? `${m[1]}.${m[2]}` : `${m[1]}.${m[2]}.${m[3]}`;
  return m[2] === '0' ? `1.${m[1]}` : `1.${m[1]}.${m[2]}`;
}
