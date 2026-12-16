import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./styles.css";

/* ------------------------------------------------------------------ */
/* Types                                                              */
/* ------------------------------------------------------------------ */

interface LauncherConfig {
  launcher_name: string;
  server_address: string;
  minecraft_version: string;
  loader: string;
  loader_version: string;
  modpack_url: string;
  news_url: string;
  microsoft_client_id: string;
  server_status_url: string;
  ram_mb: number;
  java_path: string;
  game_dir: string;
}

interface Account {
  type: "offline" | "microsoft";
  username: string;
  uuid: string;
  access_token: string;
  refresh_token?: string | null;
  xuid?: string | null;
  expires_at: number;
}

interface NewsItem {
  title: string;
  body: string;
  date: string;
  tag: string;
  url?: string | null;
  image?: string | null;
}

interface NewsFeed {
  items: NewsItem[];
  source: "remote" | "local";
}

interface ServerStatus {
  online: boolean;
  players_online: number;
  players_max: number;
  version: string;
  motd: string;
  icon?: string | null;
  address: string;
}

interface ModItem {
  name: string;
  url: string;
  sha1?: string | null;
}

interface ModpackInfo {
  name: string;
  version: string;
  minecraft?: string | null;
  neoforge?: string | null;
  mods: ModItem[];
}

interface SyncResult {
  name: string;
  version: string;
  total: number;
  downloaded: number;
  skipped: number;
  removed: number;
  mods: { name: string; status: string }[];
}

interface UpdateInfo {
  available: boolean;
  version: string;
  notes: string;
  url: string;
}

interface ProgressEvent {
  task: string;
  current: number;
  total: number;
  message: string;
}

interface DeviceCodeEvent {
  user_code: string;
  verification_uri: string;
  message: string;
  expires_in: number;
}

/* ------------------------------------------------------------------ */
/* State & helpers                                                    */
/* ------------------------------------------------------------------ */

const DEMO_CONFIG: LauncherConfig = {
  launcher_name: "Ply Launcher",
  server_address: "acted-tumor.tun.ply.gg",
  minecraft_version: "1.21.1",
  loader: "neoforge",
  loader_version: "21.1.243",
  modpack_url: "bundled:create-fly-high",
  news_url: "",
  microsoft_client_id: "",
  server_status_url: "https://api.mcsrvstat.us/3/",
  ram_mb: 6144,
  java_path: "",
  game_dir: "",
};

let config: LauncherConfig = { ...DEMO_CONFIG };
let account: Account | null = null;
let serverStatus: ServerStatus | null = null;
let newsFeed: NewsFeed | null = null;
let modpackInfo: ModpackInfo | null = null;
let modpackStatuses: string[] = [];
let updateInfo: UpdateInfo | null = null;
let gameRunning = false;
let launching = false;
let msPending = false;
let consoleOpen = false;
let deviceCodeUrl = "https://microsoft.com/link";
let serverTimer: number | undefined;

function $<T extends HTMLElement = HTMLElement>(sel: string): T {
  const node = document.querySelector<T>(sel);
  if (!node) throw new Error(`Arayüz öğesi bulunamadı: ${sel}`);
  return node;
}

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

async function api<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    throw new Error("Bu işlem yalnızca launcher uygulamasında çalışır.");
  }
  try {
    return await invoke<T>(cmd, args);
  } catch (error) {
    const message =
      typeof error === "string"
        ? error
        : error instanceof Error
          ? error.message
          : "Bilinmeyen bir hata oluştu.";
    throw new Error(message);
  }
}

function toast(message: string, kind: "info" | "error" | "warn" = "info", ms = 4200): void {
  const container = $("#toast-container");
  const node = document.createElement("div");
  node.className = `toast ${kind === "info" ? "" : kind}`;
  node.textContent = message;
  container.appendChild(node);
  window.setTimeout(() => {
    node.style.opacity = "0";
    node.style.transition = "opacity .25s";
    window.setTimeout(() => node.remove(), 260);
  }, ms);
}

function loaderLabel(loader: string): string {
  return loader.toLowerCase() === "forge" ? "Forge" : "NeoForge";
}

function avatarUrl(uuid: string, size = 64): string {
  return `https://mc-heads.net/avatar/${encodeURIComponent(uuid)}/${size}`;
}

function setAvatar(img: HTMLImageElement, uuid?: string): void {
  img.onerror = () => {
    img.onerror = null;
    img.src = "/logo.svg";
  };
  if (uuid) {
    img.src = avatarUrl(uuid, 64);
    img.classList.remove("hidden");
  } else {
    img.src = "/logo.svg";
  }
}

/* ------------------------------------------------------------------ */
/* Navigation                                                         */
/* ------------------------------------------------------------------ */

const navigated = new Set<string>();

function switchView(name: string): void {
  document.querySelectorAll<HTMLElement>(".view").forEach((view) => {
    view.classList.toggle("active", view.id === `view-${name}`);
  });
  document.querySelectorAll<HTMLElement>(".nav-item").forEach((item) => {
    item.classList.toggle("active", item.dataset.view === name);
  });

  if (!navigated.has(name)) {
    navigated.add(name);
  }
  if (name === "modpack") void loadModpack();
  if (name === "news") void loadNews();
  if (name === "settings") renderSettings();
}

function wireNavigation(): void {
  document.querySelectorAll<HTMLElement>("[data-view]").forEach((btn) => {
    btn.addEventListener("click", () => switchView(btn.dataset.view ?? "home"));
  });
  document.querySelectorAll<HTMLElement>("[data-goto]").forEach((btn) => {
    btn.addEventListener("click", () => switchView(btn.dataset.goto ?? "home"));
  });
}

/* ------------------------------------------------------------------ */
/* Config / identity rendering                                        */
/* ------------------------------------------------------------------ */

function renderBrand(): void {
  $("#brand-name").textContent = config.launcher_name;
  $("#hero-title").textContent = config.launcher_name;
  $("#hero-sub").textContent = `${loaderLabel(config.loader)} · ${config.minecraft_version} · ${config.server_address}`;
  $("#server-address").textContent = config.server_address;
  document.title = config.launcher_name;
}

function renderAccount(): void {
  const loggedIn = Boolean(account);
  const name = account?.username ?? "Giriş yap";
  const typeText = account
    ? account.type === "microsoft"
      ? "Microsoft hesabı"
      : "Offline hesap"
    : "Offline veya Microsoft hesabı ile giriş yap";

  $("#account-name").textContent = name;
  $("#account-name-large").textContent = account?.username ?? "Giriş yapılmadı";
  $("#account-type").textContent = typeText;
  setAvatar($<HTMLImageElement>("#account-avatar"), account?.uuid);
  setAvatar($<HTMLImageElement>("#account-avatar-large"), account?.uuid);

  $("#login-open-btn").classList.toggle("hidden", loggedIn);
  $("#logout-btn").classList.toggle("hidden", !loggedIn);
  $("#account-action").textContent = loggedIn ? "Değiştir" : "Giriş yap";

  const eyebrow = $("#hero-eyebrow");
  if (account) {
    eyebrow.textContent = `${account.username.toUpperCase()} · HAZIR`;
  } else {
    eyebrow.textContent = "SUNUCUYA HAZIR";
  }
}

function renderSettings(): void {
  const fields: (keyof LauncherConfig)[] = [
    "launcher_name",
    "server_address",
    "minecraft_version",
    "loader",
    "loader_version",
    "java_path",
    "game_dir",
    "modpack_url",
    "news_url",
    "microsoft_client_id",
  ];

  for (const key of fields) {
    const input = document.querySelector<HTMLInputElement | HTMLSelectElement>(`#cfg-${key}`);
    if (input) {
      input.value = String(config[key] ?? "");
    }
  }

  const ram = $<HTMLInputElement>("#cfg-ram_mb");
  ram.value = String(config.ram_mb);
  $("#ram-value").textContent = String(config.ram_mb);

  const msNotice = $("#ms-not-configured");
  msNotice.classList.toggle("hidden", config.microsoft_client_id.trim().length > 0);
}

async function loadConfig(): Promise<void> {
  if (isTauri()) {
    config = await api<LauncherConfig>("get_config");
  }
  renderBrand();
  renderSettings();
}

/* ------------------------------------------------------------------ */
/* Server status                                                      */
/* ------------------------------------------------------------------ */

async function loadServerStatus(): Promise<void> {
  const pill = $("#server-pill");
  const pillText = $("#server-pill-text");
  try {
    const status = await api<ServerStatus>("get_server_status");
    serverStatus = status;
    pill.classList.toggle("online", status.online);
    pill.classList.toggle("offline", !status.online);
    pillText.textContent = status.online
      ? `${status.address} · ${status.players_online}/${status.players_max} oyuncu`
      : `${status.address} · çevrimdışı`;

    $("#status-badge").textContent = status.online ? "Çevrimiçi" : "Çevrimdışı";
    $("#status-badge").className = `badge ${status.online ? "online" : "offline"}`;
    $("#server-motd").textContent = status.motd || (status.online ? "Açıklama yok" : "Sunucu şu anda kapalı");
    $("#server-version").textContent = status.version ? `Sürüm ${status.version}` : "Sürüm bilinmiyor";
    $("#players-online").textContent = String(status.online ? status.players_online : 0);
    $("#players-max").textContent = String(status.online ? status.players_max : 0);

    const icon = $("#server-icon");
    if (status.icon) {
      icon.innerHTML = `<img src="${escapeHtml(status.icon)}" alt="" />`;
    } else {
      icon.textContent = status.online ? "✓" : "?";
    }
  } catch {
    serverStatus = null;
    pill.classList.remove("online");
    pill.classList.add("offline");
    pillText.textContent = `${config.server_address} · durum alınamadı`;
    $("#status-badge").textContent = "Bilinmiyor";
    $("#status-badge").className = "badge";
  }
}

/* ------------------------------------------------------------------ */
/* News                                                               */
/* ------------------------------------------------------------------ */

function newsItemNode(item: NewsItem, compact = false): HTMLElement {
  const node = document.createElement(item.url ? "button" : "div");
  node.className = `news-item${item.url ? " clickable" : ""}`;
  if (item.url) {
    node.addEventListener("click", () => void openUrl(item.url as string));
  }
  const head = document.createElement("div");
  head.className = "news-head";
  if (item.tag) {
    const tag = document.createElement("span");
    tag.className = "news-tag";
    tag.textContent = item.tag;
    head.appendChild(tag);
  }
  const title = document.createElement("strong");
  title.textContent = item.title;
  head.appendChild(title);
  const date = document.createElement("span");
  date.className = "news-date";
  date.textContent = item.date;
  head.appendChild(date);

  const body = document.createElement("p");
  body.className = "news-body";
  body.textContent = compact && item.body.length > 160 ? `${item.body.slice(0, 160)}…` : item.body;

  node.append(head, body);
  return node;
}

function renderNews(): void {
  const items = newsFeed?.items ?? [];
  const preview = $("#news-preview");
  const feed = $("#news-feed");
  preview.innerHTML = "";
  feed.innerHTML = "";

  if (items.length === 0) {
    preview.innerHTML = '<div class="empty">Henüz haber yok.</div>';
    feed.innerHTML = '<div class="empty">Henüz haber yok.</div>';
    return;
  }

  for (const item of items.slice(0, 2)) preview.appendChild(newsItemNode(item, true));
  for (const item of items) {
    const card = document.createElement("article");
    card.className = "news-card";
    const head = document.createElement("div");
    head.className = "news-head";
    if (item.tag) {
      const tag = document.createElement("span");
      tag.className = "news-tag";
      tag.textContent = item.tag;
      head.appendChild(tag);
    }
    const date = document.createElement("span");
    date.className = "news-date";
    date.textContent = item.date;
    head.appendChild(date);
    const title = document.createElement("h3");
    title.textContent = item.title;
    const body = document.createElement("p");
    body.textContent = item.body;
    const foot = document.createElement("div");
    foot.className = "news-foot";
    if (newsFeed?.source === "local") {
      const local = document.createElement("span");
      local.className = "muted small";
      local.textContent = "Yerel duyuru";
      foot.appendChild(local);
    }
    if (item.url) {
      const link = document.createElement("button");
      link.className = "link";
      link.textContent = "Devamını oku →";
      link.addEventListener("click", () => void openUrl(item.url as string));
      foot.appendChild(link);
    }
    card.append(head, title, body, foot);
    feed.appendChild(card);
  }
}

async function loadNews(): Promise<void> {
  try {
    newsFeed = await api<NewsFeed>("get_news");
  } catch {
    newsFeed = null;
  }
  renderNews();
}

/* ------------------------------------------------------------------ */
/* Modpack                                                            */
/* ------------------------------------------------------------------ */

function renderModpack(): void {
  const card = $("#modpack-card");
  card.innerHTML = "";

  if (!config.modpack_url.trim()) {
    card.innerHTML = `
      <div class="empty">
        Mod paketi URL'si tanımlanmamış.<br />
        <button class="link" id="modpack-open-settings">Ayarlardan ekle</button>
      </div>`;
    $("#modpack-open-settings")?.addEventListener("click", () => switchView("settings"));
    return;
  }

  if (!modpackInfo) {
    card.innerHTML = '<div class="empty">Mod paketi bilgisi alınamadı.</div>';
    return;
  }

  const summary = document.createElement("div");
  summary.className = "modpack-summary";
  summary.innerHTML = `
    <div class="modpack-title">
      <strong>${escapeHtml(modpackInfo.name || "Mod Paketi")}</strong>
      <span>${modpackInfo.mods.length} dosya · manifest v${escapeHtml(modpackInfo.version || "?")}</span>
    </div>
    <div class="pill-row">
      <span class="pill">${escapeHtml(loaderLabel(config.loader))} ${escapeHtml(String(modpackInfo.neoforge ?? config.loader_version))}</span>
      <span class="pill">Minecraft ${escapeHtml(String(modpackInfo.minecraft ?? config.minecraft_version))}</span>
    </div>`;
  card.appendChild(summary);

  if (modpackInfo.mods.length === 0) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = "Manifestte mod bulunamadı.";
    card.appendChild(empty);
    return;
  }

  const table = document.createElement("table");
  table.className = "mod-table";
  const thead = document.createElement("thead");
  thead.innerHTML = "<tr><th style='width:44px'>#</th><th>Dosya</th><th style='width:110px'>Durum</th></tr>";
  const tbody = document.createElement("tbody");
  modpackInfo.mods.forEach((mod, index) => {
    const tr = document.createElement("tr");
    const status = modpackStatuses[index] ?? "Eşitlenecek";
    const statusClass = status === "güncel" ? "ok" : status === "indirildi" ? "done" : "";
    tr.innerHTML = `
      <td class="muted">${index + 1}</td>
      <td class="mod-name">${escapeHtml(mod.name)}</td>
      <td><span class="mod-status ${statusClass}">${escapeHtml(status)}</span></td>`;
    tbody.appendChild(tr);
  });
  table.append(thead, tbody);
  card.appendChild(table);
}

async function loadModpack(): Promise<void> {
  if (!config.modpack_url.trim()) {
    modpackInfo = null;
    renderModpack();
    return;
  }
  try {
    modpackInfo = await api<ModpackInfo>("get_modpack_info");
  } catch (error) {
    modpackInfo = null;
    toast((error as Error).message, "error");
  }
  renderModpack();
}

async function syncModpack(): Promise<void> {
  if (!config.modpack_url.trim()) {
    toast("Önce Ayarlar'dan mod paketi URL'si ekle.", "warn");
    switchView("settings");
    return;
  }
  const btn = $<HTMLButtonElement>("#modpack-sync-btn");
  btn.disabled = true;
  btn.textContent = "Eşitleniyor...";
  try {
    const result = await api<SyncResult>("sync_modpack");
    modpackStatuses = result.mods.map((item) => item.status);
    toast(
      `Mod paketi eşitlendi: ${result.downloaded} indirildi, ${result.skipped} güncel, ${result.removed} kaldırıldı.`,
      "info",
      6000,
    );
    await loadModpack();
  } catch (error) {
    toast((error as Error).message, "error", 7000);
  } finally {
    btn.disabled = false;
    btn.textContent = "Eşitle";
  }
}

/* ------------------------------------------------------------------ */
/* Login                                                              */
/* ------------------------------------------------------------------ */

function openLogin(): void {
  $("#login-modal").classList.remove("hidden");
  $("#ms-not-configured").classList.toggle("hidden", config.microsoft_client_id.trim().length > 0);
  window.setTimeout(() => $<HTMLInputElement>("#offline-username").focus(), 60);
}

function closeLogin(): void {
  $("#login-modal").classList.add("hidden");
}

async function offlineLogin(): Promise<void> {
  const input = $<HTMLInputElement>("#offline-username");
  const username = input.value.trim();
  if (!/^[A-Za-z0-9_]{3,16}$/.test(username)) {
    toast("Kullanıcı adı 3-16 karakter olmalı (harf, rakam, alt çizgi).", "warn");
    return;
  }
  const btn = $<HTMLButtonElement>("#offline-login-btn");
  btn.disabled = true;
  try {
    account = await api<Account>("offline_login", { username });
    renderAccount();
    closeLogin();
    toast(`Hoş geldin, ${account.username}!`);
  } catch (error) {
    toast((error as Error).message, "error");
  } finally {
    btn.disabled = false;
  }
}

async function microsoftLogin(): Promise<void> {
  if (!config.microsoft_client_id.trim()) {
    toast("Microsoft girişi için Ayarlar'da Client ID tanımlamalısın.", "warn", 6000);
    closeLogin();
    switchView("settings");
    return;
  }
  if (msPending) return;
  msPending = true;
  const btn = $<HTMLButtonElement>("#ms-login-btn");
  btn.disabled = true;
  btn.textContent = "Giriş bekleniyor...";
  $("#ms-modal").classList.remove("hidden");
  $("#device-code").textContent = "--------";
  try {
    account = await api<Account>("microsoft_login");
    renderAccount();
    closeLogin();
    $("#ms-modal").classList.add("hidden");
    toast(`Hoş geldin, ${account.username}!`);
  } catch (error) {
    const message = (error as Error).message;
    $("#ms-modal").classList.add("hidden");
    if (!message.toLowerCase().includes("iptal")) {
      toast(message, "error", 8000);
    }
  } finally {
    msPending = false;
    btn.disabled = false;
    btn.textContent = "Microsoft ile Giriş Yap";
  }
}

async function cancelMicrosoftLogin(): Promise<void> {
  try {
    await api("cancel_ms_login");
  } catch {
    /* yoksay */
  }
  $("#ms-modal").classList.add("hidden");
}

async function logout(): Promise<void> {
  try {
    await api("logout");
  } catch (error) {
    toast((error as Error).message, "error");
    return;
  }
  account = null;
  renderAccount();
  toast("Çıkış yapıldı.");
}

async function refreshAccount(): Promise<void> {
  if (!isTauri()) return;
  try {
    account = await api<Account | null>("get_current_account");
    renderAccount();
    if (account?.type === "microsoft") {
      try {
        const refreshed = await api<Account | null>("refresh_account");
        if (refreshed) {
          account = refreshed;
          renderAccount();
        }
      } catch {
        /* sessizce geç: token süresi dolmuş olabilir, giriş gerekecek */
      }
    }
  } catch {
    account = null;
  }
}

/* ------------------------------------------------------------------ */
/* Launch                                                             */
/* ------------------------------------------------------------------ */

const TASK_LABELS: Record<string, string> = {
  java: "Java hazırlanıyor",
  stage: "Hazırlanıyor",
  minecraft: "Minecraft dosyaları",
  libraries: "Kütüphaneler",
  assets: "Oyun varlıkları",
  loader: "Mod yükleyici kuruluyor",
  modpack: "Mod paketi eşitleniyor",
  update: "Güncelleme indiriliyor",
};

function showProgress(task: string, current: number, total: number, message: string): void {
  const box = $("#launch-status");
  const bar = $("#progress-bar");
  box.classList.remove("hidden");
  $("#progress-label").textContent = message || TASK_LABELS[task] || "Hazırlanıyor...";
  if (total > 0) {
    const pct = Math.max(0, Math.min(100, Math.round((current / total) * 100)));
    bar.classList.remove("indeterminate");
    $("#progress-fill").style.width = `${pct}%`;
    $("#progress-pct").textContent = `${pct}%`;
  } else {
    bar.classList.add("indeterminate");
    $("#progress-pct").textContent = "";
  }
}

function hideProgress(): void {
  $("#launch-status").classList.add("hidden");
  $("#progress-fill").style.width = "0%";
}

function setGameRunning(running: boolean): void {
  gameRunning = running;
  $("#stop-btn").classList.toggle("hidden", !running);
  const play = $<HTMLButtonElement>("#play-btn");
  play.disabled = launching || running;
  $("#play-label").textContent = running ? "ÇALIŞIYOR" : "OYNA";
}

async function launchGame(): Promise<void> {
  if (!account) {
    openLogin();
    return;
  }
  if (launching || gameRunning) return;
  launching = true;
  const play = $<HTMLButtonElement>("#play-btn");
  play.disabled = true;
  $("#play-label").textContent = "BAŞLATILIYOR";
  showProgress("stage", 0, 0, "Oyun hazırlanıyor...");
  appendLog(`[launcher] ${account.username} için oyun hazırlanıyor...`);
  let started = false;
  try {
    await api("launch_game");
    started = true;
    $("#play-label").textContent = "AÇILIYOR";
    appendLog("[launcher] Oyun süreci başlatıldı.");
  } catch (error) {
    toast((error as Error).message, "error", 9000);
    appendLog(`[launcher] HATA: ${(error as Error).message}`);
    hideProgress();
  } finally {
    launching = false;
    if (!started) {
      setGameRunning(false);
    } else if (gameRunning) {
      setGameRunning(true);
    }
  }
}

async function stopGame(): Promise<void> {
  try {
    await api("kill_game");
    toast("Oyun kapatılıyor...", "warn");
  } catch (error) {
    toast((error as Error).message, "error");
  }
}

/* ------------------------------------------------------------------ */
/* Console                                                            */
/* ------------------------------------------------------------------ */

function appendLog(line: string): void {
  const consoleEl = $("#console");
  const span = document.createElement("span");
  if (/error|exception|failed|hata|severe/i.test(line)) {
    span.className = "err";
  } else if (/done|success|loaded|tamamlandı|başarı/i.test(line)) {
    span.className = "ok";
  }
  span.textContent = `${line}\n`;
  consoleEl.appendChild(span);
  while (consoleEl.childElementCount > 1200) {
    consoleEl.firstElementChild?.remove();
  }
  consoleEl.scrollTop = consoleEl.scrollHeight;
}

function setConsoleOpen(open: boolean): void {
  consoleOpen = open;
  $("#console").classList.toggle("hidden", !open);
  $("#console-toggle").textContent = open ? "Gizle" : "Göster";
  if (open) {
    const consoleEl = $("#console");
    consoleEl.scrollTop = consoleEl.scrollHeight;
  }
}

/* ------------------------------------------------------------------ */
/* Updates                                                            */
/* ------------------------------------------------------------------ */

async function checkUpdate(manual = false): Promise<void> {
  try {
    updateInfo = await api<UpdateInfo | null>("check_update");
  } catch (error) {
    if (manual) toast((error as Error).message, "error");
    return;
  }

  const btn = $("#update-btn");
  if (updateInfo?.available) {
    btn.textContent = `Güncelleme: v${updateInfo.version}`;
    btn.classList.remove("hidden");
    if (manual) toast(`Yeni sürüm bulundu: v${updateInfo.version}`, "warn");
  } else {
    btn.classList.add("hidden");
    if (manual) toast("Launcher güncel.", "info");
  }
}

async function installUpdate(): Promise<void> {
  if (!updateInfo?.available) return;
  if (!window.confirm(`v${updateInfo.version} sürümü indirilip kurulacak. Launcher yeniden başlayacak. Devam edilsin mi?`)) {
    return;
  }
  const btn = $<HTMLButtonElement>("#update-btn");
  btn.disabled = true;
  btn.textContent = "İndiriliyor...";
  try {
    await api("install_update", { url: updateInfo.url });
  } catch (error) {
    toast((error as Error).message, "error", 8000);
    btn.disabled = false;
    btn.textContent = `Güncelleme: v${updateInfo.version}`;
  }
}

/* ------------------------------------------------------------------ */
/* Settings                                                           */
/* ------------------------------------------------------------------ */

async function saveSettings(): Promise<void> {
  const value = (id: string): string =>
    document.querySelector<HTMLInputElement | HTMLSelectElement>(`#${id}`)?.value ?? "";

  const next: LauncherConfig = {
    ...config,
    launcher_name: value("cfg-launcher_name").trim() || "Ply Launcher",
    server_address: value("cfg-server_address").trim(),
    minecraft_version: value("cfg-minecraft_version").trim() || "1.21.1",
    loader: value("cfg-loader") || "neoforge",
    loader_version: value("cfg-loader_version").trim(),
    modpack_url: value("cfg-modpack_url").trim(),
    news_url: value("cfg-news_url").trim(),
    microsoft_client_id: value("cfg-microsoft_client_id").trim(),
    ram_mb: Number($<HTMLInputElement>("#cfg-ram_mb").value) || 6144,
    java_path: value("cfg-java_path").trim(),
    game_dir: value("cfg-game_dir").trim(),
  };

  if (!next.loader_version) {
    toast("Mod yükleyici sürümü boş olamaz.", "warn");
    return;
  }
  if (next.ram_mb < 1024) {
    toast("En az 1024 MB bellek ayırmalısın.", "warn");
    return;
  }

  const btn = $<HTMLButtonElement>("#settings-save");
  btn.disabled = true;
  try {
    await api("save_config", { config: next });
    config = next;
    renderBrand();
    renderSettings();
    renderAccount();
    showProgress("stage", 0, 0, "Ayarlar kaydedildi");
    window.setTimeout(hideProgress, 1200);
    toast("Ayarlar kaydedildi.");
    navigated.delete("modpack");
    if (serverTimer) window.clearInterval(serverTimer);
    void loadServerStatus();
    serverTimer = window.setInterval(() => void loadServerStatus(), 60_000);
    if (config.modpack_url) void loadModpack();
  } catch (error) {
    toast((error as Error).message, "error");
  } finally {
    btn.disabled = false;
  }
}

/* ------------------------------------------------------------------ */
/* Misc actions                                                       */
/* ------------------------------------------------------------------ */

async function openUrl(url: string): Promise<void> {
  try {
    await api("open_url", { url });
  } catch (error) {
    toast((error as Error).message, "error");
  }
}

async function openGameFolder(): Promise<void> {
  try {
    await api("open_game_folder");
  } catch (error) {
    toast((error as Error).message, "error");
  }
}

/* ------------------------------------------------------------------ */
/* Events                                                             */
/* ------------------------------------------------------------------ */

async function wireBackendEvents(): Promise<void> {
  if (!isTauri()) return;

  await listen<ProgressEvent>("progress", (event) => {
    const { task, current, total, message } = event.payload;
    if (task === "update") {
      if (total > 0) {
        const pct = Math.round((current / total) * 100);
        const btn = $("#update-btn");
        btn.textContent = `Güncelleme %${pct}`;
      }
      return;
    }
    showProgress(task, current, total, message);
  });

  await listen<string>("log", (event) => {
    appendLog(event.payload);
  });

  await listen<string>("game-log", (event) => {
    appendLog(event.payload);
  });

  await listen("game-started", () => {
    setGameRunning(true);
    hideProgress();
    toast("Oyun başlatıldı. İyi oyunlar!");
  });

  await listen<{ code: number | null }>("game-exited", (event) => {
    setGameRunning(false);
    hideProgress();
    const code = event.payload?.code;
    toast(code && code !== 0 ? `Oyun kapandı (çıkış kodu ${code}).` : "Oyun kapandı.", code && code !== 0 ? "warn" : "info");
    appendLog(`[launcher] Oyun kapandı${code !== null && code !== undefined ? ` (kod ${code})` : ""}.`);
  });

  await listen<DeviceCodeEvent>("ms-device-code", (event) => {
    const payload = event.payload;
    $("#device-code").textContent = payload.user_code;
    deviceCodeUrl = payload.verification_uri || "https://microsoft.com/link";
    $("#device-url").textContent = deviceCodeUrl;
    $("#ms-modal").classList.remove("hidden");
  });
}

/* ------------------------------------------------------------------ */
/* Wire UI                                                            */
/* ------------------------------------------------------------------ */

function wireUi(): void {
  wireNavigation();

  $("#play-btn").addEventListener("click", () => void launchGame());
  $("#stop-btn").addEventListener("click", () => void stopGame());

  $("#account-btn").addEventListener("click", openLogin);
  $("#account-action").addEventListener("click", openLogin);
  $("#login-open-btn").addEventListener("click", openLogin);
  $("#logout-btn").addEventListener("click", () => void logout());

  document.querySelectorAll<HTMLElement>("[data-close]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.close;
      if (!id) return;
      if (id === "ms-modal") {
        void cancelMicrosoftLogin();
      } else {
        $(`#${id}`).classList.add("hidden");
      }
    });
  });

  document.querySelectorAll<HTMLElement>(".tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      document.querySelectorAll<HTMLElement>(".tab").forEach((t) => t.classList.toggle("active", t === tab));
      const name = tab.dataset.tab;
      $("#tab-offline").classList.toggle("hidden", name !== "offline");
      $("#tab-microsoft").classList.toggle("hidden", name !== "microsoft");
    });
  });

  $("#offline-login-btn").addEventListener("click", () => void offlineLogin());
  $("#offline-username").addEventListener("keydown", (event) => {
    if ((event as KeyboardEvent).key === "Enter") void offlineLogin();
  });
  $("#ms-login-btn").addEventListener("click", () => void microsoftLogin());
  $("#ms-open-settings").addEventListener("click", () => {
    closeLogin();
    switchView("settings");
  });

  $("#device-open").addEventListener("click", () => void openUrl(deviceCodeUrl));
  $("#device-cancel").addEventListener("click", () => void cancelMicrosoftLogin());

  $("#console-toggle").addEventListener("click", () => setConsoleOpen(!consoleOpen));
  $("#open-folder-btn").addEventListener("click", () => void openGameFolder());
  $("#settings-open-folder").addEventListener("click", () => void openGameFolder());
  $("#settings-save").addEventListener("click", () => void saveSettings());

  $("#modpack-refresh-btn").addEventListener("click", () => void loadModpack());
  $("#modpack-sync-btn").addEventListener("click", () => void syncModpack());
  $("#news-refresh-btn").addEventListener("click", () => void loadNews());

  const ram = $<HTMLInputElement>("#cfg-ram_mb");
  ram.addEventListener("input", () => {
    $("#ram-value").textContent = ram.value;
  });

  $("#update-btn").addEventListener("click", () => void installUpdate());
}

/* ------------------------------------------------------------------ */
/* Boot                                                               */
/* ------------------------------------------------------------------ */

async function boot(): Promise<void> {
  wireUi();
  await wireBackendEvents();

  try {
    await loadConfig();
  } catch (error) {
    toast((error as Error).message, "error");
  }

  setGameRunning(false);

  const versionEl = $("#launcher-version");
  if (isTauri()) {
    try {
      const version = await api<string>("get_launcher_version");
      versionEl.textContent = `v${version}`;
    } catch {
      versionEl.textContent = "v0.1.3";
    }
  }

  await refreshAccount();
  void loadServerStatus();
  serverTimer = window.setInterval(() => void loadServerStatus(), 60_000);
  void loadNews();
  if (config.modpack_url) void loadModpack();
  void checkUpdate(false);
  appendLog(`[launcher] ${config.launcher_name} başlatıldı.`);
}

void boot();
