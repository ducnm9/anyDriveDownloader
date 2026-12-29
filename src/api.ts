import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface Account {
  email: string;
}

export interface DriveFile {
  id: string;
  name: string;
  mimeType: string;
  size: number | null;
  md5Checksum: string | null;
  canDownload: boolean;
  /** Đường dẫn con tương đối (khi lấy từ thư mục) */
  relDir: string;
}

export interface ResolveResult {
  files: DriveFile[];
  errors: { link: string; message: string }[];
  warnings: string[];
}

export interface SkippedFile {
  name: string;
  reason: string;
}

export interface EnqueueResult {
  jobs: Job[];
  skipped: SkippedFile[];
}

export type JobStatus =
  | "queued"
  | "downloading"
  | "verifying"
  | "paused"
  | "done"
  | "skipped"
  | "error";

export interface Job {
  id: string;
  account: string;
  fileId: string;
  name: string;
  size: number;
  md5: string | null;
  destPath: string;
  downloaded: number;
  status: JobStatus;
  error: string | null;
}

export interface Progress {
  id: string;
  downloaded: number;
  total: number;
  speed: number;
  status: JobStatus;
  error: string | null;
}

export interface Settings {
  maxConcurrentFiles: number;
  connectionsPerFile: number;
  chunkSizeMb: number;
  lastDestDir: string | null;
}

export interface ViewerDownload {
  job: Job;
  /** Chất lượng luồng bắt được từ trình xem Drive: "360p" | "720p" | "1080p" */
  quality: string;
}

export const api = {
  login: () => invoke<Account>("auth_login"),
  accounts: () => invoke<Account[]>("auth_list"),
  logout: (email: string) => invoke<void>("auth_logout", { email }),
  resolve: (account: string, text: string) =>
    invoke<ResolveResult>("resolve_links", { account, text }),
  enqueue: (account: string, files: DriveFile[], destDir: string) =>
    invoke<EnqueueResult>("enqueue", { account, files, destDir }),
  jobs: () => invoke<Job[]>("list_jobs"),
  pause: (id: string) => invoke<void>("pause_job", { id }),
  resume: (id: string) => invoke<void>("resume_job", { id }),
  remove: (id: string) => invoke<void>("remove_job", { id }),
  clearFinished: () => invoke<void>("clear_finished"),
  reveal: (path: string) => invoke<void>("reveal_path", { path }),
  downloadViaViewer: (account: string, fileId: string, name: string, destDir: string, relDir: string) =>
    invoke<ViewerDownload>("download_via_viewer", { account, fileId, name, destDir, relDir }),
  downloadFileSmart: (account: string, fileId: string, name: string, destDir: string, relDir: string) =>
    invoke<ViewerDownload>("download_file_smart", { account, fileId, name, destDir, relDir }),
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
  onProgress: (cb: (p: Progress) => void): Promise<UnlistenFn> =>
    listen<Progress>("job-progress", (e) => cb(e.payload)),
};
