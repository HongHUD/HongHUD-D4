// WebView boundary only. Imported guide data stays in the original game model.
interface Window {
  ipc: {postMessage(message: string): void};
}
declare const overlayStates: Record<string, [id: string, tone: string, label: string]>;

interface PanelSettings {
  enabled: boolean;
  maxMb: number;
  qualityNotice?: {host:string; recipient:string; region:string} | null;
  qualityChoice?: boolean | null;
  qualityStarted?: boolean;
  qualityStopUnsaved?: boolean;
  path: string;
  error?: string | null;
  snapshotKey?: number;
  bossGameplayOnly?: boolean;
  alwaysShowDetails?: boolean;
  hellwyrmAvailable?: boolean;
  hellwyrmMinimap?: boolean;
  hellwyrmWorld?: boolean;
}
type SettingChange =
  | {snapshot_hotkey: number}
  | {boss_gameplay_only: boolean}
  | {hellwyrm_minimap: boolean}
  | {hellwyrm_world: boolean}
  | {always_show_affix_details: boolean}
  | {perf_telemetry: boolean}
  | {quality_sharing: boolean}
  | {diagnostics_max_mb: number};
interface UpdateStatus {
  state: 'preferences' | 'available' | 'current' | 'progress' | 'restart' | 'error' | 'disabled';
  message?: string;
  version?: string;
  previous?: {version:string; backupBytes:number|null; undo:boolean} | null;
  fixed?: boolean;
  checking?: boolean;
  stage?: string;
  code?: string;
  source?: string;
  http?: number;
  received?: number;
  total?: number;
  wait?: number;
  switching?: boolean;
  attempt?: number;
}
interface OverlayStatus {
  variant: number;
  visible: boolean;
  visibility_requested?: boolean;
  state: string;
  last_match?: string | null;
  last_problem?: string | null;
  error?: string | null;
  affix_issue?: string | null;
}
interface CardRow {
  kind: string;
  icon: string;
  runs: [string,string][];
  label: string;
  roll: string;
  core: boolean;
  seal: boolean;
}
interface CardPreview {
  grade: string;
  art: string;
  rows: CardRow[];
}
type ShelfAction =
  | {action: 'history' | 'undo' | 'open' | 'source' | 'article' | 'forget'}
  | {action: 'note'; text: string}
  | {action: 'version'; stamp: number}
  | {action: 'star'; on: boolean}
  | {action: 'move'; on: boolean; anchor: string | null; after: boolean};
type PanelCommand =
  | {ready: true}
  | {guideSite: string}
  | {gameLanguage: 'zhCN' | 'enUS'}
  | {open_scene_reports: true}
  | {update: 'check'}
  | {update: 'pin'; fixed:boolean}
  | {update: 'install'; version:string}
  | {update: 'rollback'; version:string; data:boolean}
  | {boss: 'preview' | {lead:number; sound:boolean; pinned:boolean}}
  | SettingChange
  | {open_log_directory: true}
  | {open_privacy: true}
  | {usage_tab: 'gear'|'skills'|'boards'|'merc'|'warplan'|'compare'; build_key:number}
  | ({guide: string; build_key?: number} & ShelfAction)
  | {refresh: true; build_key: number}
  | {restore: true; build_key: number}
  | {paste_guide: true}
  | {cancel_import: true}
  | {import: string; online: boolean; articleUrl?: string}
  | {offer_ticket: number; choose_index?: number; save_update?: true; favorite_only?: boolean}
  | {core_affix: string; checked: boolean; bd: string; build_key: number}
  | {variant: number; build_key: number}
  | ({targetCard: number; variant: number; index: number} & CardPreview);
