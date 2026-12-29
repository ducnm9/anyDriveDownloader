import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type Account, type DriveFile, type Job, type Settings } from "./api";

const STATUS_LABEL: Record<Job["status"], string> = {
  queued: "Chờ tải",
  downloading: "Đang tải",
  verifying: "Kiểm tra",
  paused: "Tạm dừng",
  done: "Hoàn tất",
  skipped: "Đã có sẵn",
  error: "Lỗi",
};

function fmtBytes(n: number | null | undefined): string {
  if (n == null) return "—";
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = n;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(i === 0 ? 0 : 1)} ${u[i]}`;
}

function fmtEta(remaining: number, speed: number): string {
  if (!speed) return "—";
  const s = Math.round(remaining / speed);
  const m = Math.floor(s / 60);
  return m > 0 ? `${m}p ${s % 60}s` : `${s}s`;
}

/** Video: ưu tiên MIME, dự phòng theo đuôi tệp khi Drive trả application/octet-stream. */
function isVideoFile(file: DriveFile): boolean {
  return (
    file.mimeType.startsWith("video/") ||
    /\.(mp4|m4v|mov|mkv|webm|avi|3gp)$/i.test(file.name)
  );
}

export default function App() {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [account, setAccount] = useState<string>("");
  const [links, setLinks] = useState("");
  const [destDir, setDestDir] = useState<string>("");
  const [preview, setPreview] = useState<DriveFile[]>([]);
  const [resolveErrors, setResolveErrors] = useState<{ link: string; message: string }[]>([]);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [speeds, setSpeeds] = useState<Record<string, number>>({});
  const [settings, setSettings] = useState<Settings | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [batchProgress, setBatchProgress] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ text: string; kind: "info" | "warn" } | null>(null);

  const refreshJobs = useCallback(() => api.jobs().then(setJobs), []);

  useEffect(() => {
    api.accounts().then((list) => {
      setAccounts(list);
      if (list.length) setAccount(list[0].email);
    });
    api.getSettings().then((s) => {
      setSettings(s);
      if (s.lastDestDir) setDestDir(s.lastDestDir);
    });
    refreshJobs();
    const un = api.onProgress((p) => {
      setJobs((prev) =>
        prev.map((j) =>
          j.id === p.id ? { ...j, downloaded: p.downloaded, status: p.status, error: p.error } : j,
        ),
      );
      setSpeeds((prev) => ({ ...prev, [p.id]: p.speed }));
    });
    return () => {
      un.then((f) => f());
    };
  }, [refreshJobs]);

  const run = async (label: string, fn: () => Promise<void>) => {
    setBusy(label);
    setMessage(null);
    setNotice(null);
    try {
      await fn();
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(null);
    }
  };

  const notify = (text: string, kind: "info" | "warn" = "info") => {
    setMessage(null);
    setNotice({ text, kind });
  };

  const login = () =>
    run("login", async () => {
      const acc = await api.login();
      const list = await api.accounts();
      setAccounts(list);
      setAccount(acc.email);
    });

  const logout = () =>
    run("logout", async () => {
      await api.logout(account);
      const list = await api.accounts();
      setAccounts(list);
      setAccount(list[0]?.email ?? "");
    });

  const chooseDir = async (): Promise<string | null> => {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir === "string") {
      setDestDir(dir);
      if (settings) {
        const next = { ...settings, lastDestDir: dir };
        setSettings(next);
        void api.setSettings(next).catch(() => {});
      }
      return dir;
    }
    return null;
  };

  /** Chưa chọn thư mục thì hỏi luôn, để nút tải không bao giờ bị "chết". */
  const ensureDestDir = async (): Promise<string | null> => destDir || chooseDir();

  const doResolve = (text: string) =>
    run("resolve", async () => {
      const r = await api.resolve(account, text);
      setPreview(r.files);
      setResolveErrors(r.errors);
      if (r.warnings.length) notify(r.warnings.join(" "), "warn");
    });

  const resolve = () => doResolve(links);

  // Auto-resolve khi dán/sửa link: debounce 600ms sau lần sửa cuối
  const lastResolved = useRef("");
  useEffect(() => {
    const text = links.trim();
    if (!account || !text || text === lastResolved.current) return;
    const t = setTimeout(() => {
      lastResolved.current = text;
      void doResolve(text);
    }, 600);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [links, account]);

  // Xoá sạch textarea → xoá preview
  useEffect(() => {
    if (!links.trim()) {
      setPreview([]);
      setResolveErrors([]);
      lastResolved.current = "";
    }
  }, [links]);

  const start = () =>
    run("start", async () => {
      const dir = await ensureDestDir();
      if (!dir) {
        notify("Bạn chưa chọn thư mục lưu. Hãy bấm “Chọn thư mục” rồi thử lại.", "warn");
        return;
      }
      const allowed = preview.filter((f) => f.canDownload);
      const res = await api.enqueue(account, allowed, dir);
      notify(
        res.skipped.length
          ? `Đã thêm ${res.jobs.length} video, bỏ qua ${res.skipped.length}: ${res.skipped
              .map((s) => `${s.name} (${s.reason})`)
              .join(", ")}`
          : `Đã thêm ${res.jobs.length} video vào hàng đợi.`,
        res.skipped.length ? "warn" : "info",
      );
      setPreview([]);
      setLinks("");
      await refreshJobs();
    });

  const downloadViaViewer = (file: DriveFile) =>
    run(`viewer-${file.id}`, async () => {
      const dir = await ensureDestDir();
      if (!dir) {
        notify("Bạn chưa chọn thư mục lưu. Hãy bấm “Chọn thư mục” rồi thử lại.", "warn");
        return;
      }
      const res = await api.downloadFileSmart(account, file.id, file.name, dir, file.relDir);
      notify(
        `Đã thêm “${res.job.name}” vào hàng đợi tải (${res.quality} · ${fmtBytes(res.job.size)}).`,
      );
      await refreshJobs();
    });

  // Batch: tải hết video chỉ-xem, mỗi file một lần gọi 3 tầng, pacing 4s chống rate-limit
  const viewOnly = preview.filter((f) => !f.canDownload && isVideoFile(f));
  const downloadAllViewOnly = () =>
    run("batch", async () => {
      const dir = await ensureDestDir();
      if (!dir) {
        notify("Bạn chưa chọn thư mục lưu. Hãy bấm “Chọn thư mục” rồi thử lại.", "warn");
        return;
      }
      const targets = preview.filter((f) => !f.canDownload && isVideoFile(f));
      let ok = 0;
      for (const [i, f] of targets.entries()) {
        if (i > 0) await new Promise((r) => setTimeout(r, 4000)); // pacing chống rate-limit
        setBatchProgress(`${i + 1}/${targets.length}`);
        try {
          await api.downloadFileSmart(account, f.id, f.name, dir, f.relDir);
          ok++;
        } catch (e) {
          notify(`“${f.name}”: ${e}`, "warn");
        }
      }
      setBatchProgress(null);
      notify(`Đã thêm ${ok}/${targets.length} video chỉ-xem vào hàng đợi.`);
      await refreshJobs();
    });

  const lineCount = useMemo(
    () => new Set(links.split(/\s+/).filter(Boolean)).size,
    [links],
  );
  const active = useMemo(() => {
    const running = jobs.filter((j) => j.status === "downloading");
    const speed = running.reduce((s, j) => s + (speeds[j.id] ?? 0), 0);
    const remaining = running.reduce((s, j) => s + Math.max(0, j.size - j.downloaded), 0);
    return { n: running.length, speed, remaining };
  }, [jobs, speeds]);
  const downloadable = preview.filter((f) => f.canDownload).length;

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">Drive Downloader</div>
        <div className="account">
          {accounts.length > 0 && (
            <select value={account} onChange={(e) => setAccount(e.target.value)}>
              {accounts.map((a) => (
                <option key={a.email} value={a.email}>
                  {a.email}
                </option>
              ))}
            </select>
          )}
          <button onClick={login} disabled={busy === "login"}>
            {busy === "login" ? "Đang chờ trình duyệt…" : accounts.length ? "Thêm tài khoản" : "Đăng nhập Google"}
          </button>
          {account && (
            <button className="ghost" onClick={logout}>
              Đăng xuất
            </button>
          )}
        </div>
      </header>

      {message && <div className="alert">{message}</div>}
      {notice && (
        <div className={notice.kind === "warn" ? "notice warn" : "notice"}>{notice.text}</div>
      )}

      <details className="card guide">
        <summary>Hướng dẫn sử dụng lần đầu</summary>
        <ol className="guide-steps">
          <li>
            Bấm <strong>Đăng nhập Google</strong> ở góc phải và cấp quyền xem Drive. Có thể thêm nhiều tài khoản
            bằng nút <strong>Thêm tài khoản</strong>.
          </li>
          <li>
            Dán link file hoặc thư mục vào ô <strong>Link Google Drive</strong>, bấm <strong>Kiểm tra link</strong>,
            rồi chọn thư mục lưu bằng nút <strong>Chọn thư mục</strong>. Nếu chưa chọn, cạnh “Lưu vào” sẽ hiện cảnh
            báo màu vàng và app sẽ tự hỏi thư mục khi bạn bắt đầu tải.
          </li>
          <li>
            Video hiện <strong>Tải được</strong>: bấm <strong>Bắt đầu tải</strong> để tải bản gốc qua Drive API.
          </li>
          <li>
            Video hiện <strong>Chủ sở hữu không cho tải</strong> (chỉ xem): bấm <strong>Tải qua trình xem</strong>.
            Cửa sổ Chrome mới sẽ mở — lần đầu hãy đăng nhập Google trong cửa sổ đó, bấm <strong>Play</strong> nếu
            video chưa tự phát, chờ đến khi app báo đã bắt được luồng (tối đa 180 giây). Video sẽ tự vào bảng
            <strong> Tiến độ tải</strong> và tải về thư mục đã chọn.
          </li>
          <li>
            Theo dõi và điều khiển trong bảng <strong>Tiến độ tải</strong>: <strong>Dừng</strong>,{" "}
            <strong>Tiếp tục</strong>, <strong>Mở</strong> tệp hoặc <strong>Xoá</strong> mục. Số luồng / kích thước
            khúc nằm ở <strong>Cài đặt tải</strong> cuối trang.
          </li>
        </ol>
        <p className="muted guide-note">
          Chỉ tải nội dung bạn sở hữu hoặc được phép tải. Chi tiết và xử lý sự cố xem tệp{" "}
          <span className="mono">HUONG_DAN_SU_DUNG.md</span> trong thư mục dự án.
        </p>
      </details>

      <section className="card">
        <h2>Link Google Drive</h2>
        <textarea
          rows={5}
          placeholder={"Dán link file hoặc thư mục, mỗi dòng một link\nhttps://drive.google.com/file/d/.../view"}
          value={links}
          onChange={(e) => setLinks(e.target.value)}
        />
        <div className="row">
          <span className="muted">{lineCount} link</span>
          <button onClick={resolve} disabled={!account || !lineCount || busy === "resolve"}>
            {busy === "resolve" ? "Đang kiểm tra…" : "Kiểm tra link"}
          </button>
        </div>

        <div className="row">
          <span className={destDir ? "muted" : "warn-text"}>
            {destDir
              ? `Lưu vào: ${destDir}`
              : "Chưa chọn thư mục lưu — app sẽ hỏi khi bắt đầu tải"}
          </span>
          <button className="ghost" onClick={chooseDir}>
            Chọn thư mục
          </button>
        </div>

        {(preview.length > 0 || resolveErrors.length > 0) && (
          <table>
            <thead>
              <tr>
                <th>Tên</th>
                <th>Dung lượng</th>
                <th>Trạng thái</th>
                <th>Thao tác</th>
              </tr>
            </thead>
            <tbody>
              {preview.map((f) => (
                <tr key={f.id}>
                  <td>{f.relDir ? `${f.relDir}/` : ""}{f.name}</td>
                  <td>{fmtBytes(f.size)}</td>
                  <td>
                    {f.canDownload ? (
                      <span className="tag ok">Tải được</span>
                    ) : (
                      <span className="tag warn">Chủ sở hữu không cho tải</span>
                    )}
                  </td>
                  <td className="actions">
                    {isVideoFile(f) && (
                      <button
                        className="ghost"
                        onClick={() => downloadViaViewer(f)}
                        disabled={busy === `viewer-${f.id}`}
                        title={
                          destDir
                            ? "Bắt luồng phát của Drive rồi tải video về (ưu tiên bắt thẳng, không cần Chrome nếu video public)"
                            : "Sẽ hỏi chọn thư mục lưu rồi bắt luồng video"
                        }
                      >
                        {busy === `viewer-${f.id}` ? "Đang bắt video…" : "Tải qua trình xem"}
                      </button>
                    )}
                  </td>
                </tr>
              ))}
              {resolveErrors.map((e) => (
                <tr key={e.link}>
                  <td className="mono">{e.link}</td>
                  <td>—</td>
                  <td>
                    <span className="tag err">{e.message}</span>
                  </td>
                  <td />
                </tr>
              ))}
            </tbody>
          </table>
        )}

        {preview.some(isVideoFile) && (
          <p className="muted viewer-hint">
            Video “Chủ sở hữu không cho tải”: bấm <strong>Tải hết video chỉ-xem</strong> (hoặc nút từng
            video) — app ưu tiên bắt thẳng luồng phát của Drive; video public thì không cần mở gì, còn lại
            app sẽ mở Chrome (profile riêng, tự phát video, đóng tab sau khi bắt). Đăng nhập Google trong
            cửa sổ Chrome đó nếu được yêu cầu; sau khi bắt được luồng, app tự tải video về thư mục đã chọn.
          </p>
        )}

        <div className="row end">
          {viewOnly.length > 0 && (
            <button
              className="ghost"
              onClick={downloadAllViewOnly}
              disabled={busy === "batch"}
              title="Tải hết video chỉ-xem: ưu tiên bắt thẳng luồng phát (video public không cần Chrome), không được thì mở Chrome tự phát rồi bắt luồng"
            >
              {batchProgress ? `${batchProgress} · ` : ""}Tải hết video chỉ-xem ({viewOnly.length})
            </button>
          )}
          <button
            className="primary"
            onClick={start}
            disabled={!downloadable || busy === "start"}
          >
            Bắt đầu tải {downloadable ? `(${downloadable})` : ""}
          </button>
        </div>
      </section>

      <section className="card">
        <div className="row">
          <h2>Tiến độ tải</h2>
          {active.n > 0 && (
            <span className="muted">
              ⬇ {fmtBytes(active.speed)}/s · còn ~{fmtEta(active.remaining, active.speed)} · {active.n} video
            </span>
          )}
          <button className="ghost" onClick={() => api.clearFinished().then(refreshJobs)}>
            Xoá mục đã xong
          </button>
        </div>
        {jobs.length === 0 ? (
          <p className="muted">Chưa có video nào trong hàng đợi.</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Video</th>
                <th>Tiến độ</th>
                <th>Dung lượng</th>
                <th>Tốc độ</th>
                <th>Còn lại</th>
                <th>Trạng thái</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {jobs.map((j) => {
                const pct = j.size ? Math.floor((j.downloaded / j.size) * 100) : 0;
                const speed = j.status === "downloading" ? speeds[j.id] ?? 0 : 0;
                return (
                  <tr key={j.id}>
                    <td title={j.destPath}>{j.name}</td>
                    <td>
                      <div className="bar">
                        <div style={{ width: `${pct}%` }} />
                      </div>
                      {pct}%
                    </td>
                    <td>
                      {fmtBytes(j.downloaded)} / {fmtBytes(j.size)}
                    </td>
                    <td>{speed ? `${fmtBytes(speed)}/s` : "—"}</td>
                    <td>{speed ? fmtEta(j.size - j.downloaded, speed) : "—"}</td>
                    <td>
                      <span
                        className={`tag s-${j.status}`}
                        title={
                          j.error ??
                          (j.status === "skipped"
                            ? "Đã có file cùng dung lượng tại đích — bỏ qua, không tải lại"
                            : "")
                        }
                      >
                        {STATUS_LABEL[j.status]}
                      </span>
                    </td>
                    <td className="actions">
                      {(j.status === "downloading" || j.status === "queued") && (
                        <button className="ghost" onClick={() => api.pause(j.id)}>
                          Dừng
                        </button>
                      )}
                      {(j.status === "paused" || j.status === "error") && (
                        <button className="ghost" onClick={() => api.resume(j.id)}>
                          Tiếp tục
                        </button>
                      )}
                      {j.status === "done" && (
                        <button className="ghost" onClick={() => api.reveal(j.destPath)}>
                          Mở
                        </button>
                      )}
                      <button className="ghost" onClick={() => api.remove(j.id).then(refreshJobs)}>
                        Xoá
                      </button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </section>

      {settings && (
        <details className="card">
          <summary>Cài đặt tải</summary>
          <div className="settings">
            <label>
              Số video tải cùng lúc
              <input
                type="number"
                min={1}
                max={8}
                value={settings.maxConcurrentFiles}
                onChange={(e) => setSettings({ ...settings, maxConcurrentFiles: +e.target.value })}
              />
            </label>
            <label>
              Số luồng mỗi video
              <input
                type="number"
                min={1}
                max={16}
                value={settings.connectionsPerFile}
                onChange={(e) => setSettings({ ...settings, connectionsPerFile: +e.target.value })}
              />
            </label>
            <label>
              Kích thước khúc (MB)
              <input
                type="number"
                min={1}
                max={256}
                value={settings.chunkSizeMb}
                onChange={(e) => setSettings({ ...settings, chunkSizeMb: +e.target.value })}
              />
            </label>
            <button onClick={() => api.setSettings(settings)}>Lưu</button>
          </div>
        </details>
      )}
    </div>
  );
}
