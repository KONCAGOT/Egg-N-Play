/** What the Rust side answers. The shapes are written by hand here and must match `crates/egg-core/src/types.rs`. */
export const SERVER_TYPES = ['vanilla', 'forge', 'neoforge', 'fabric', 'paper', 'purpur'] as const;
export type ServerType = (typeof SERVER_TYPES)[number];
export type ServerState = 'stopped' | 'starting' | 'online' | 'stopping' | 'error';
export type LaunchSpec = { kind: 'jar'; file: string } | { kind: 'args'; file: string };
export interface BackupPolicy { enabled: boolean; everyHours: number; keep: number }
export interface ServerMeta {
  schema: 1;
  id: string;
  name: string;
  type: ServerType;
  mcVersion: string;
  build: string;
  launch: LaunchSpec;
  javaMajor: number;
  ramMin: number;
  ramMax: number;
  jvmArgs: string;
  aikar: boolean;
  autoRestart: boolean;
  backup: BackupPolicy;
  /** Keys that this exact version wrote by itself in server.properties. */
  supportedKeys: string[];
  /** server.properties changes waiting for the next start. */
  pending: Record<string, string>;
  /** Settings that newer versions moved from server.properties to game rules. */
  rules: { pvp?: boolean; commandBlocks?: boolean };
  /** Players to add as operator and to the whitelist when the server is first online. */
  firstPlayers: string[];
  crop: number;
  createdAt: string;
  eulaAcceptedAt: string;
  lastBackupAt?: string;
  /** Address that a tunnel such as playit.gg gives to friends on the internet. */
  publicAddress?: string;
  /** Ask the router, with UPnP, to let friends in while this server is online. */
  upnp?: boolean;
  /** An outside port that the router would keep open for ever and that could not be closed yet. */
  upnpLeft?: number;
  /** Version 1.0.0 lost its settings and nobody has decided about the whitelist yet. */
  settingsLost?: boolean;
}
export interface GameVersion { id: string; stable: boolean }
export interface BuildInfo { id: string; stable: boolean; recommended?: boolean;
  /** Its maker never closed Log4Shell in it. This app does it. */
  oldLog?: boolean }
export interface Progress { stage: string; done?: number; total?: number; note?: string }
export interface LiveStats { cpu: number; ram: number; uptime: number; players: string[]; tps: number | null }
export interface ConsoleLine { n: number; text: string; level: 'info' | 'warn' | 'error' | 'cmd' | 'app'; }
export interface PlainError { code: string; params: Record<string, string | number>; detail: string }
export interface Finding { code: string; params: Record<string, string> }
export interface TaskInfo { id: string; kind: string; name: string; serverId: string | null; progress: Progress; state: 'running' | 'done' | 'failed' | 'cancelled'; error?: PlainError; cancellable: boolean; result?: unknown }
/** The port that the router opens for friends while the server is online. */
export interface Door { state: 'closed' | 'opening' | 'open' | 'failed'; address: string; reason: 'noRouter' | 'refused' | 'shared' | 'localOnly' | null }
export interface ServerView {
  id: string; name: string; type: ServerType; mcVersion: string; build: string; crop: number; dir: string;
  state: ServerState; busy: boolean; restartNeeded: boolean; stats: LiveStats; maxPlayers: number;
  ramMin: number; ramMax: number; ip: string; port: number; lan: string | null; publicAddress: string; upnp: boolean; door: Door; javaMajor: number; error: PlainError | null; findings: Finding[]; oldLog?: boolean;
  /** Version 1.0.0 lost the whitelist that was chosen, and anybody may come in. */
  whitelistLost?: boolean;
}
export interface ServerSettings {
  name: string; ramMin: number; ramMax: number; jvmArgs: string; aikar: boolean; autoRestart: boolean; backup: ServerMeta['backup'];
  rules: ServerMeta['rules']; props: Record<string, string>; supported: string[]; pendingKeys: string[]; restartNeeded: boolean; ruleKeys: string[];
}
export interface CreateRequest {
  name: string; type: ServerType; mcVersion: string; build: string; ramMin: number; ramMax: number; port: number; ip: string;
  props: Record<string, string>; rules: ServerMeta['rules']; player: string; eula: boolean;
}
export interface SettingsPatch { name?: string; ramMin?: number; ramMax?: number; jvmArgs?: string; aikar?: boolean; autoRestart?: boolean; backup?: ServerMeta['backup']; rules?: ServerMeta['rules']; props?: Record<string, string>; publicAddress?: string }
export type BackupKind = 'manual' | 'programado' | 'version' | 'mundo' | 'restaurar';
export interface BackupInfo { file: string; kind: BackupKind; mc: string; full: boolean; at: string; size: number }
export interface WorldInfo { name: string; active: boolean; size: number; modified: string }
export type Warning = 'wrongLoader' | 'wrongVersion' | 'clientOnly' | 'unreadable' | null;
export interface ModInfo { file: string; enabled: boolean; name: string; version: string; id: string; loaders: string[]; range: string; size: number; warning: Warning }
export interface Hit { id: string; slug: string; title: string; description: string; author: string; downloads: number; icon: string }
export interface PlayerEntry { name: string; uuid: string }
export interface PlayerLists { ops: PlayerEntry[]; whitelist: PlayerEntry[]; banned: (PlayerEntry & { reason: string })[] }
export type PlayerList = 'ops' | 'whitelist' | 'banned';
export interface LocalAddress { address: string; label: string; virtual: boolean }
export type PingResult = { ok: true; version: string; players: number; max: number; ms: number } | { ok: false; reason: 'dns' | 'refused' | 'timeout' | 'notMinecraft' };
