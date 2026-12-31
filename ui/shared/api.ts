import type { BackupInfo, BuildInfo, ConsoleLine, CreateRequest, GameVersion, Hit, LocalAddress, ModInfo, PingResult, PlainError, PlayerList, PlayerLists, ServerSettings, ServerType, ServerView, SettingsPatch, TaskInfo, WorldInfo } from '../core/types';
import type { Lang } from './i18n';

export type { ServerView, ServerSettings, TaskInfo, SettingsPatch, CreateRequest, PlainError, BackupInfo, WorldInfo, ModInfo, Hit, PlayerLists, PlayerList, BuildInfo, ConsoleLine, GameVersion, ServerType, LocalAddress };

export interface AppSettings {
  v: 2; root: string | null; lang: Lang; animateLogo: boolean; animations: boolean; sounds: boolean; volume: number;
  /** Size of the page inside the window. 1 is normal. */
  scale: number; window: { mode: 'normal' | 'maximized' | 'fullscreen'; w: number; h: number };
  onClose: 'background' | 'quit'; askClose: boolean; contact: string; lastPlayer: string;
  updateCheck: boolean; skipVersion: string;
  /** The person already read that a mod is a program. */
  modsNotice: boolean;
}
/** What the window looks like now ("maximized", "fullscreen" or "1280x800") and what fits on this screen. */
export interface WindowState { current: string; sizes: string[]; scales: number[]; scale: number }
export type AddressCheck = PingResult | { ok: false; reason: 'offline' };
export interface AppInfo { settings: AppSettings; version: string; reducedMotion: boolean; window: WindowState; suggestedRoot: string; javas: number[]; resume: Route | null;
  /** A newer version to tell about. `canUpdate` is false when this copy does not know where it is published. */
  update: string | null; canUpdate: boolean }
/** Where the page was, so that it can come back there after resting in the background. */
export interface Route { page: { at: 'farm' | 'server' | 'config' | 'guide'; id?: string }; tab?: string; history?: Record<string, string[]> }
export type Drag = { kind: 'over'; x: number; y: number } | { kind: 'leave' } | { kind: 'drop'; x: number; y: number; files: string[] }
/** A server made without this app. `arguments` is what it asks Java for that is not usual. */
export interface FoundServer { path: string; type: ServerType | null; mcVersion: string; build: string; name: string; arguments: string[] }
export interface FolderCheck { path: string; cloud: boolean; free: number }

/** Every call that the window may make. The main process only answers to these names. */
export interface Api {
  ready(): void; keepPage(route: Route, busy: boolean): void; closing(): void; closeAnswer(mode: 'background' | 'quit', remember: boolean): void;
  setWindow(v: string): void; toBackground(): void; checkAddress(id: string, address: string): AddressCheck; openPlayit(): void; setUpnp(id: string, on: boolean): void; leaveOpen(id: string): void; openUpdate(): void;
  info(): AppInfo; saveSettings(p: Partial<AppSettings>): AppSettings; pickRoot(): FolderCheck | null; checkRoot(p: string): FolderCheck; useRoot(p: string): void; openRoot(): void;
  list(): ServerView[]; tasks(): TaskInfo[]; cancelTask(id: string): void; memory(): { total: number; free: number; assigned: number; running: string[] };
  versions(t: ServerType, snapshots: boolean): { list: GameVersion[]; offline: boolean }; builds(t: ServerType, mc: string): BuildInfo[]; nextPort(): number; checkPort(id: string | null, ip: string, port: number): { status: 'ok' | 'inUse' | 'notMine' | 'otherServer'; name?: string }; addresses(): LocalAddress[];
  create(r: CreateRequest): string; start(id: string): void; stop(id: string): boolean; restart(id: string): boolean; forceStop(id: string): void; send(id: string, c: string): boolean; console(id: string): ConsoleLine[];
  settings(id: string): ServerSettings; updateSettings(id: string, p: SettingsPatch): void; rawProps(id: string): string; saveRawProps(id: string, t: string): void;
  mods(id: string): ModInfo[]; addMods(id: string, files: string[]): ModInfo[]; pickMods(id: string): ModInfo[]; setModEnabled(id: string, f: string, on: boolean): void; deleteMod(id: string, f: string): void; searchMods(id: string, q: string, offset: number): { hits: Hit[]; total: number; installed: string[] }; installMod(id: string, project: string): string;
  players(id: string): PlayerLists & { online: string[]; firstPlayers: string[] }; editPlayer(id: string, l: PlayerList, name: string, add: boolean): void; kick(id: string, name: string): void;
  worlds(id: string): WorldInfo[]; pickWorld(kind: 'zip' | 'folder'): string | null; importWorld(id: string, source: string, replace: boolean): string; exportWorld(id: string, name: string): string | null; useWorld(id: string, name: string): void; resetWorld(id: string, seed: string | null): string;
  backups(id: string): BackupInfo[]; backup(id: string): string; restore(id: string, file: string): string; deleteBackup(id: string, file: string): void; openBackups(id: string): void;
  changeVersion(id: string, mc: string, build: string): string; duplicate(id: string, name: string): string; remove(id: string, withBackups: boolean): void; openFolder(id: string): void;
  pickServerFolder(): FoundServer | null; importFolder(p: string, r: { name: string; type: ServerType; mcVersion: string; build: string; eula: boolean; trust: boolean; keepArguments: boolean }): string;
  firewall(id: string): void; copy(text: string): void; openEula(): void;
}
export interface Events { changed: string | null; lines: { id: string; lines: ConsoleLine[] }; task: TaskInfo; root: null; window: WindowState; notice: string; closing: null; drag: Drag; update: string | null }
export type Reply = { ok: true; value: unknown } | { ok: false; error: PlainError };
