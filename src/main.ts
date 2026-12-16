import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./styles.css";

/* ------------------------------------------------------------------ */
/* Types                                                              */
/* ------------------------------------------------------------------ */

interface ServerEntry {
  name: string;
  address: string;
}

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
  language: string;
  theme: string;
  update_channel: string;
  discord_rpc: boolean;
  discord_client_id: string;
  minimize_to_tray: boolean;
  skin_model: string;
  servers: ServerEntry[];
}

interface SearchHit {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  icon_url?: string | null;
  downloads: number;
  project_type: string;
}

interface InstalledMod {
  file_name: string;
  name: string;
  enabled: boolean;
  size: number;
}

interface ModpackSelection {
  url: string;
  file_name: string;
  version_number: string;
  sha1?: string | null;
}

interface ModUpdate {
  file_name: string;
  name: string;
  new_file_name: string;
  version_number: string;
  url: string;
  sha1?: string | null;
}

interface BackupInfo {
  file_name: string;
  size: number;
  created_secs: number;
}

interface ScreenshotInfo {
  name: string;
  data_url: string;
  modified_secs: number;
}

interface SkinInfo {
  data_url: string;
  model: string;
  has_skin: boolean;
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
  language: "tr",
  theme: "purple",
  update_channel: "stable",
  discord_rpc: true,
  discord_client_id: "",
  minimize_to_tray: false,
  skin_model: "classic",
  servers: [],
};

let config: LauncherConfig = { ...DEMO_CONFIG, servers: [] };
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
let modsTab: "installed" | "search" = "installed";
let installedMods: InstalledMod[] = [];
let modUpdates: ModUpdate[] = [];
let searchHits: SearchHit[] = [];
let backups: BackupInfo[] = [];
let screenshots: ScreenshotInfo[] = [];
let skinData: SkinInfo = { data_url: "", model: "classic", has_skin: false };
let launcherVersion = "0.1.5-beta.1";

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
/* Localization, theme & Discord presence                             */
/* ------------------------------------------------------------------ */

const originalTexts = new WeakMap<Text, string>();
const SKIP_TRANSLATE =
  "#console, #toast-container, #news-preview, #news-feed, #modpack-card, #mods-installed, #mods-search-results, #mods-updates, #servers-list, #gallery-grid, #backup-list, #notes-body, .mod-name, .mod-status, #device-code, #device-url, #account-name, #account-name-large, #hero-title, #hero-sub, #hero-eyebrow, #brand-name, #server-pill-text, #server-address, #server-motd, #server-version, #players-online, #players-max, #play-label, #launcher-version, #update-btn, #progress-label, #progress-pct, #status-badge, #lightbox-img, #skin-preview, #notes-version";

const EN_DICT: Record<string, string> = {
  "Ana Sayfa": "Home",
  "Mod Paketi": "Modpack",
  "Modlar": "Mods",
  "Sunucular": "Servers",
  "Galeri": "Gallery",
  "Haberler": "News",
  "Ayarlar": "Settings",
  "Notlar": "Notes",
  "Klasör": "Folder",
  "Güncelleme mevcut": "Update available",
  "Giriş yap": "Sign in",
  "Sunucu durumu kontrol ediliyor": "Checking server status",
  AYARLAR: "SETTINGS",
  Durdur: "Stop",
  "Sunucu Durumu": "Server Status",
  "Kontrol ediliyor": "Checking",
  "Çevrimiçi": "Online",
  Kapasite: "Capacity",
  Hesap: "Account",
  "Değiştir": "Change",
  "Giriş yapılmadı": "Not signed in",
  "Offline veya Microsoft hesabı ile giriş yap": "Sign in with an offline or Microsoft account",
  "Giriş Yap": "Sign In",
  "Çıkış Yap": "Sign Out",
  "Son Haberler": "Latest News",
  "Tümünü gör": "View all",
  Konsol: "Console",
  Göster: "Show",
  Gizle: "Hide",
  "Sunucunun mod listesini senkronize et.": "Sync the server's mod list.",
  Yenile: "Refresh",
  "Eşitle": "Sync",
  "Mod paketi bilgisi yükleniyor...": "Loading modpack info...",
  "Modrinth'ten mod ara, kur ve yüklü modlarını yönet.": "Search, install and manage mods from Modrinth.",
  "Güncellemeleri Kontrol Et": "Check for Updates",
  "Yüklü Modlar": "Installed Mods",
  Modrinth: "Modrinth",
  Mod: "Mod",
  Modpack: "Modpack",
  Ara: "Search",
  "Yüklü modlar yükleniyor...": "Loading installed mods...",
  "Kayıtlı sunuculara tek tıkla katıl.": "Join saved servers with one click.",
  "Ana Sunucu": "Main Server",
  "Katıl": "Join",
  "Sunucu Ekle": "Add Server",
  Ad: "Name",
  Adres: "Address",
  Ekle: "Add",
  "Kayıtlı Sunucular": "Saved Servers",
  "Henüz kayıtlı sunucu yok.": "No saved servers yet.",
  "Ekran Görüntüleri": "Screenshots",
  "Oyun içi ekran görüntülerin.": "Your in-game screenshots.",
  "Ekran görüntüleri yükleniyor...": "Loading screenshots...",
  "Haberler & Duyurular": "News & Announcements",
  "Sunucudan son gelişmeler.": "Latest updates from the server.",
  "Launcher ve oyun yapılandırması.": "Launcher and game configuration.",
  "Oyun Klasörü": "Game Folder",
  Kaydet: "Save",
  Genel: "General",
  "Launcher adı": "Launcher name",
  "Sunucu adresi": "Server address",
  "Minecraft sürümü": "Minecraft version",
  "Mod yükleyici": "Mod loader",
  "Yükleyici sürümü": "Loader version",
  "Gelişmiş": "Advanced",
  "Java yolu": "Java path",
  "(boş bırakılırsa otomatik)": "(automatic if empty)",
  "Oyun klasörü": "Game folder",
  "(boş bırakılırsa varsayılan)": "(default if empty)",
  "Mod paketi kaynağı": "Modpack source",
  "Haberler JSON URL": "News JSON URL",
  "Görünüm & Güncelleme": "Appearance & Updates",
  Dil: "Language",
  Tema: "Theme",
  "Güncelleme kanalı": "Update channel",
  "Discord & Sistem": "Discord & System",
  "Discord Rich Presence'i etkinleştir": "Enable Discord Rich Presence",
  "Kapatınca sistem tepsisine küçült": "Minimize to system tray on close",
  "Skin Yöneticisi": "Skin Manager",
  "Skin dosyası (PNG)": "Skin file (PNG)",
  Model: "Model",
  "Skin'i Kaydet": "Save Skin",
  "Kaldır": "Remove",
  "Skin launcher profilinde saklanır ve önizlenir.": "Skin is saved and previewed in the launcher profile.",
  Yedekleme: "Backup",
  "Yedek Oluştur": "Create Backup",
  "Dünyalar (saves), options.txt ve launcher ayarları yedeklenir.": "Worlds (saves), options.txt and launcher settings are backed up.",
  "Yedekler yükleniyor...": "Loading backups...",
  Offline: "Offline",
  Microsoft: "Microsoft",
  "Kullanıcı adı": "Username",
  "Hesap Seç": "Choose Account",
  "Microsoft ile Giriş Yap": "Sign in with Microsoft",
  "Microsoft Girişi": "Microsoft Login",
  "Tarayıcıda şu adresi aç ve aşağıdaki kodu gir:": "Open this address in your browser and enter the code below:",
  "Tarayıcıda Aç": "Open in Browser",
  "İptal": "Cancel",
  "Giriş tamamlanınca bu pencere otomatik kapanır.": "This window closes automatically when sign-in completes.",
  "Sürüm Notları": "Release Notes",
  "Güncellemeyi Kur": "Install Update",
  "Sunucuya girmek için bir kullanıcı adı yeterli. Premium olmayan hesaplar için uygundur.":
    "A username is enough to join the server. Suitable for non-premium accounts.",
  "Microsoft hesabınla giriş yap. Premium sunucularda ve skinlerin görünmesi için gerekir.":
    "Sign in with your Microsoft account. Required for premium servers and skins.",
  "Türkçe": "Turkish",
  "Mor (Varsayılan)": "Purple (Default)",
  "Okyanus": "Ocean",
  "Açık": "Light",
  "Kararlı": "Stable",
};

function translateTextNode(node: Text): void {
  const parent = node.parentElement;
  if (!parent || parent.closest(SKIP_TRANSLATE)) return;
  let original = originalTexts.get(node);
  if (original === undefined) {
    original = node.nodeValue ?? "";
    originalTexts.set(node, original);
  }
  const trimmed = original.trim();
  if (document.documentElement.lang === "en" && EN_DICT[trimmed]) {
    const lead = original.match(/^\s*/)?.[0] ?? "";
    const trail = original.match(/\s*$/)?.[0] ?? "";
    node.nodeValue = `${lead}${EN_DICT[trimmed]}${trail}`;
  } else {
    node.nodeValue = original;
  }
}

function applyLanguage(): void {
  document.documentElement.lang = config.language === "en" ? "en" : "tr";
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  nodes.forEach(translateTextNode);
}

function applyAppearance(): void {
  document.documentElement.dataset.theme = config.theme || "purple";
}

async function refreshDiscordPresence(playing = false): Promise<void> {
  if (!isTauri()) return;
  try {
    if (config.discord_rpc && config.discord_client_id.trim()) {
      await api("discord_set_activity", {
        details: config.launcher_name,
        stateText: playing ? "Oyun oynuyor" : "Ana menüde",
      });
    } else {
      await api("discord_clear");
    }
  } catch {
    /* Discord açık değilse sessizce geç */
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
  if (name === "mods") void loadInstalledMods();
  if (name === "servers") renderServers();
  if (name === "gallery") void loadScreenshots();
  if (name === "news") void loadNews();
  if (name === "settings") {
    renderSettings();
    void loadBackups();
    void loadSkin();
  }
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
    "language",
    "theme",
    "update_channel",
    "discord_client_id",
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
  $<HTMLInputElement>("#cfg-discord_rpc").checked = config.discord_rpc;
  $<HTMLInputElement>("#cfg-minimize_to_tray").checked = config.minimize_to_tray;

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

async function launchGame(server?: string): Promise<void> {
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
    await api("launch_game", { server: server ?? null });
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
/* Mods (Modrinth & installed mod management)                         */
/* ------------------------------------------------------------------ */

function formatBytes(size: number): string {
  if (size < 1024) return `${size} B`;
  const kb = size / 1024;
  if (kb < 1024) return `${kb.toFixed(0)} KB`;
  return `${(kb / 1024).toFixed(1)} MB`;
}

function setModsTab(tab: "installed" | "search"): void {
  modsTab = tab;
  document.querySelectorAll<HTMLElement>("[data-mods-tab]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.modsTab === tab);
  });
  $("#mods-installed").classList.toggle("hidden", tab !== "installed");
  $("#mods-updates").classList.toggle("hidden", tab !== "installed" || modUpdates.length === 0);
  $("#mods-search-form").classList.toggle("hidden", tab !== "search");
  $("#mods-search-results").classList.toggle("hidden", tab !== "search");
  if (tab === "installed") {
    void loadInstalledMods();
  } else if (modrinthSearched) {
    renderSearchResults();
  } else {
    const box = $("#mods-search-results");
    box.innerHTML = '<div class="empty">Modrinth üzerinde aramak için bir mod veya mod paketi adı yaz.</div>';
  }
}

let modrinthSearched = false;

function renderInstalledMods(): void {
  const box = $("#mods-installed");
  if (installedMods.length === 0) {
    box.innerHTML = '<div class="empty">Yüklü mod bulunamadı.</div>';
    return;
  }
  box.innerHTML = installedMods
    .map(
      (mod, index) => `
      <div class="mod-row${mod.enabled ? "" : " disabled"}">
        <span class="mod-dot"></span>
        <div class="mod-row-info">
          <strong>${escapeHtml(mod.name)}</strong>
          <span class="muted small">${escapeHtml(mod.file_name)} · ${formatBytes(mod.size)}</span>
        </div>
        <div class="row-actions">
          <button class="btn btn-ghost btn-sm" data-mod-toggle="${index}">${mod.enabled ? "Devre Dışı Bırak" : "Etkinleştir"}</button>
          <button class="btn btn-ghost btn-sm danger-text" data-mod-delete="${index}">Sil</button>
        </div>
      </div>`,
    )
    .join("");

  box.querySelectorAll<HTMLButtonElement>("[data-mod-toggle]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const mod = installedMods[Number(btn.dataset.modToggle)];
      if (!mod) return;
      btn.disabled = true;
      try {
        await api("set_mod_enabled", { fileName: mod.file_name, enabled: !mod.enabled });
        toast(`${mod.name} ${mod.enabled ? "devre dışı bırakıldı" : "etkinleştirildi"}.`);
        await loadInstalledMods();
      } catch (error) {
        toast((error as Error).message, "error");
        btn.disabled = false;
      }
    });
  });

  box.querySelectorAll<HTMLButtonElement>("[data-mod-delete]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const mod = installedMods[Number(btn.dataset.modDelete)];
      if (!mod) return;
      if (!window.confirm(`${mod.name} modu silinsin mi?`)) return;
      btn.disabled = true;
      try {
        await api("delete_mod", { fileName: mod.file_name });
        toast(`${mod.name} silindi.`);
        await loadInstalledMods();
      } catch (error) {
        toast((error as Error).message, "error");
        btn.disabled = false;
      }
    });
  });
}

async function loadInstalledMods(): Promise<void> {
  try {
    installedMods = await api<InstalledMod[]>("list_installed_mods");
  } catch (error) {
    installedMods = [];
    toast((error as Error).message, "error");
  }
  renderInstalledMods();
}

function renderModUpdates(): void {
  const box = $("#mods-updates");
  if (modUpdates.length === 0) {
    box.classList.add("hidden");
    box.innerHTML = "";
    return;
  }
  box.classList.remove("hidden");
  box.innerHTML = `
    <strong class="updates-title">Kullanılabilir mod güncellemeleri (${modUpdates.length})</strong>
    ${modUpdates
      .map(
        (update, index) => `
        <div class="update-row">
          <div class="mod-row-info">
            <strong>${escapeHtml(update.name)}</strong>
            <span class="muted small">${escapeHtml(update.file_name)} → ${escapeHtml(update.version_number)}</span>
          </div>
          <button class="btn btn-primary btn-sm" data-apply-update="${index}">Güncelle</button>
        </div>`,
      )
      .join("")}`;
  box.querySelectorAll<HTMLButtonElement>("[data-apply-update]").forEach((btn) => {
    btn.addEventListener("click", () => void applyModUpdate(modUpdates[Number(btn.dataset.applyUpdate)], btn));
  });
}

async function checkModUpdates(manual = true): Promise<void> {
  const btn = $<HTMLButtonElement>("#mods-check-updates");
  if (manual) {
    btn.disabled = true;
    btn.textContent = "Kontrol ediliyor...";
  }
  try {
    modUpdates = await api<ModUpdate[]>("check_mod_updates");
    renderModUpdates();
    if (manual) {
      toast(
        modUpdates.length > 0 ? `${modUpdates.length} mod güncellemesi bulundu.` : "Tüm modlar güncel.",
        "info",
      );
    }
  } catch (error) {
    if (manual) toast((error as Error).message, "error");
  } finally {
    if (manual) {
      btn.disabled = false;
      btn.textContent = "Güncellemeleri Kontrol Et";
    }
  }
}

async function applyModUpdate(update: ModUpdate | undefined, btn: HTMLButtonElement): Promise<void> {
  if (!update) return;
  btn.disabled = true;
  btn.textContent = "Güncelleniyor...";
  try {
    await api("apply_mod_update", {
      url: update.url,
      fileName: update.new_file_name,
      sha1: update.sha1 ?? null,
      oldFileName: update.file_name,
    });
    toast(`${update.name} güncellendi.`);
    modUpdates = modUpdates.filter((item) => item !== update);
    renderModUpdates();
    await loadInstalledMods();
  } catch (error) {
    toast((error as Error).message, "error");
    btn.disabled = false;
    btn.textContent = "Güncelle";
  }
}

function renderSearchResults(): void {
  const box = $("#mods-search-results");
  if (!modrinthSearched) {
    box.innerHTML = '<div class="empty">Modrinth üzerinde aramak için bir mod veya mod paketi adı yaz.</div>';
    return;
  }
  if (searchHits.length === 0) {
    box.innerHTML = '<div class="empty">Sonuç bulunamadı.</div>';
    return;
  }
  box.innerHTML = searchHits
    .map(
      (hit, index) => `
      <article class="modrinth-card">
        <div class="modrinth-top">
          <img src="${hit.icon_url ? escapeHtml(hit.icon_url) : "/logo.svg"}" alt="" onerror="this.onerror=null;this.src='/logo.svg'" />
          <div class="modrinth-info">
            <strong>${escapeHtml(hit.title)}</strong>
            <span class="muted small">${hit.downloads.toLocaleString()} indirme · ${hit.project_type === "modpack" ? "Mod Paketi" : "Mod"}</span>
          </div>
        </div>
        <p class="modrinth-desc">${escapeHtml(hit.description || "")}</p>
        <button class="btn btn-primary btn-sm" data-hit="${index}">${hit.project_type === "modpack" ? "Paket Olarak Seç" : "Kur"}</button>
      </article>`,
    )
    .join("");
  box.querySelectorAll<HTMLButtonElement>("[data-hit]").forEach((btn) => {
    btn.addEventListener("click", () => void installSearchHit(searchHits[Number(btn.dataset.hit)], btn));
  });
}

async function searchModrinth(): Promise<void> {
  const query = $<HTMLInputElement>("#mods-search-input").value.trim();
  const kind = $<HTMLSelectElement>("#mods-search-kind").value;
  const box = $("#mods-search-results");
  box.classList.remove("hidden");
  box.innerHTML = '<div class="empty">Aranıyor...</div>';
  try {
    searchHits = await api<SearchHit[]>("modrinth_search", { query, kind });
    modrinthSearched = true;
  } catch (error) {
    searchHits = [];
    modrinthSearched = true;
    toast((error as Error).message, "error");
  }
  renderSearchResults();
}

async function installSearchHit(hit: SearchHit | undefined, btn: HTMLButtonElement): Promise<void> {
  if (!hit) return;
  const original = btn.textContent ?? "Kur";
  btn.disabled = true;
  btn.textContent = "İşleniyor...";
  try {
    if (hit.project_type === "modpack") {
      const selection = await api<ModpackSelection>("modrinth_install_modpack", { projectId: hit.project_id });
      config.modpack_url = selection.url;
      await api("save_config", { config });
      renderSettings();
      modpackInfo = null;
      navigated.delete("modpack");
      toast(`Mod paketi seçildi: ${hit.title} (${selection.version_number})`, "info", 6000);
      void loadModpack();
      btn.disabled = false;
      btn.textContent = original;
    } else {
      const installed = await api<InstalledMod>("modrinth_install_mod", { projectId: hit.project_id });
      toast(`${hit.title} kuruldu (${installed.file_name}).`, "info", 5000);
      await loadInstalledMods();
      btn.disabled = false;
      btn.textContent = "Kuruldu ✓";
      window.setTimeout(() => {
        btn.disabled = false;
        btn.textContent = original;
      }, 1800);
    }
  } catch (error) {
    toast((error as Error).message, "error", 7000);
    btn.disabled = false;
    btn.textContent = original;
  }
}

/* ------------------------------------------------------------------ */
/* Servers                                                            */
/* ------------------------------------------------------------------ */

function renderServers(): void {
  $("#servers-main-address").textContent = config.server_address || "-";
  const box = $("#servers-list");
  if (config.servers.length === 0) {
    box.innerHTML = '<div class="empty">Henüz kayıtlı sunucu yok.</div>';
    return;
  }
  box.innerHTML = config.servers
    .map(
      (server, index) => `
      <div class="server-row">
        <div class="server-row-info">
          <strong>${escapeHtml(server.name)}</strong>
          <span class="muted small">${escapeHtml(server.address)}</span>
        </div>
        <div class="row-actions">
          <button class="btn btn-primary btn-sm" data-server-join="${index}">Katıl</button>
          <button class="btn btn-ghost btn-sm danger-text" data-server-delete="${index}">Sil</button>
        </div>
      </div>`,
    )
    .join("");
  box.querySelectorAll<HTMLButtonElement>("[data-server-join]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const server = config.servers[Number(btn.dataset.serverJoin)];
      if (server) void launchGame(server.address);
    });
  });
  box.querySelectorAll<HTMLButtonElement>("[data-server-delete]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const index = Number(btn.dataset.serverDelete);
      const server = config.servers[index];
      if (!server) return;
      if (!window.confirm(`${server.name} sunucusu listeden silinsin mi?`)) return;
      try {
        await saveServers(config.servers.filter((_, itemIndex) => itemIndex !== index));
        toast("Sunucu kaldırıldı.");
      } catch (error) {
        toast((error as Error).message, "error");
      }
    });
  });
}

async function saveServers(servers: ServerEntry[]): Promise<void> {
  const next: LauncherConfig = { ...config, servers };
  await api("save_config", { config: next });
  config = next;
  renderServers();
}

async function addServer(): Promise<void> {
  const nameInput = $<HTMLInputElement>("#server-new-name");
  const addressInput = $<HTMLInputElement>("#server-new-address");
  const name = nameInput.value.trim();
  const address = addressInput.value.trim();
  if (!address || /\s/.test(address)) {
    toast("Geçerli bir sunucu adresi gir.", "warn");
    return;
  }
  try {
    await saveServers([...config.servers, { name: name || address, address }]);
    nameInput.value = "";
    addressInput.value = "";
    toast("Sunucu eklendi.");
  } catch (error) {
    toast((error as Error).message, "error");
  }
}

/* ------------------------------------------------------------------ */
/* Gallery                                                            */
/* ------------------------------------------------------------------ */

async function loadScreenshots(): Promise<void> {
  const grid = $("#gallery-grid");
  grid.innerHTML = '<div class="empty">Ekran görüntüleri yükleniyor...</div>';
  try {
    screenshots = await api<ScreenshotInfo[]>("list_screenshots");
  } catch (error) {
    screenshots = [];
    grid.innerHTML = `<div class="empty">${escapeHtml((error as Error).message)}</div>`;
    return;
  }
  if (screenshots.length === 0) {
    grid.innerHTML = '<div class="empty">Henüz ekran görüntüsü yok. Oyun içinde F2 ile ekran görüntüsü alabilirsin.</div>';
    return;
  }
  grid.innerHTML = screenshots
    .map(
      (shot, index) => `
      <button class="gallery-item" data-shot="${index}">
        <img src="${shot.data_url}" alt="${escapeHtml(shot.name)}" loading="lazy" />
        <span>${escapeHtml(shot.name)}</span>
      </button>`,
    )
    .join("");
  grid.querySelectorAll<HTMLButtonElement>("[data-shot]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const shot = screenshots[Number(btn.dataset.shot)];
      if (!shot) return;
      const img = $<HTMLImageElement>("#lightbox-img");
      img.src = shot.data_url;
      img.alt = shot.name;
      $("#lightbox-modal").classList.remove("hidden");
    });
  });
}

/* ------------------------------------------------------------------ */
/* Backups                                                            */
/* ------------------------------------------------------------------ */

async function loadBackups(): Promise<void> {
  const box = $("#backup-list");
  try {
    backups = await api<BackupInfo[]>("list_backups");
  } catch (error) {
    backups = [];
    box.innerHTML = `<div class="empty">${escapeHtml((error as Error).message)}</div>`;
    return;
  }
  if (backups.length === 0) {
    box.innerHTML = '<div class="empty">Henüz yedek yok.</div>';
    return;
  }
  box.innerHTML = backups
    .map(
      (backup, index) => `
      <div class="backup-row">
        <div class="backup-info">
          <strong>${escapeHtml(backup.file_name)}</strong>
          <span class="muted small">${formatBytes(backup.size)} · ${new Date(backup.created_secs * 1000).toLocaleString()}</span>
        </div>
        <div class="row-actions">
          <button class="btn btn-ghost btn-sm" data-backup-restore="${index}">Geri Yükle</button>
          <button class="btn btn-ghost btn-sm danger-text" data-backup-delete="${index}">Sil</button>
        </div>
      </div>`,
    )
    .join("");
  box.querySelectorAll<HTMLButtonElement>("[data-backup-restore]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const backup = backups[Number(btn.dataset.backupRestore)];
      if (!backup) return;
      if (
        !window.confirm(
          `${backup.file_name} geri yüklenecek. Mevcut dünyalar (saves) bu yedektekiyle değiştirilecek. Devam edilsin mi?`,
        )
      ) {
        return;
      }
      btn.disabled = true;
      try {
        await api("restore_backup", { fileName: backup.file_name });
        config = await api<LauncherConfig>("get_config");
        applyAppearance();
        applyLanguage();
        renderBrand();
        renderSettings();
        renderServers();
        toast("Yedek geri yüklendi.", "info", 5000);
        await loadBackups();
      } catch (error) {
        toast((error as Error).message, "error");
        btn.disabled = false;
      }
    });
  });
  box.querySelectorAll<HTMLButtonElement>("[data-backup-delete]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const backup = backups[Number(btn.dataset.backupDelete)];
      if (!backup) return;
      if (!window.confirm(`${backup.file_name} silinsin mi?`)) return;
      btn.disabled = true;
      try {
        await api("delete_backup", { fileName: backup.file_name });
        toast("Yedek silindi.");
        await loadBackups();
      } catch (error) {
        toast((error as Error).message, "error");
        btn.disabled = false;
      }
    });
  });
}

async function createBackup(btn: HTMLButtonElement): Promise<void> {
  btn.disabled = true;
  btn.textContent = "Oluşturuluyor...";
  try {
    const backup = await api<BackupInfo>("create_backup");
    toast(`Yedek oluşturuldu: ${backup.file_name}`, "info", 5000);
    await loadBackups();
  } catch (error) {
    toast((error as Error).message, "error");
  } finally {
    btn.disabled = false;
    btn.textContent = "Yedek Oluştur";
  }
}

/* ------------------------------------------------------------------ */
/* Skin                                                               */
/* ------------------------------------------------------------------ */

function renderSkin(): void {
  const img = $<HTMLImageElement>("#skin-preview");
  img.src = skinData.has_skin && skinData.data_url ? skinData.data_url : "/logo.svg";
  const modelSel = $<HTMLSelectElement>("#skin-model");
  modelSel.value = skinData.model || config.skin_model || "classic";
}

async function loadSkin(): Promise<void> {
  if (isTauri()) {
    try {
      skinData = await api<SkinInfo>("get_skin");
    } catch {
      /* yoksay */
    }
  }
  renderSkin();
}

async function saveSkin(btn: HTMLButtonElement): Promise<void> {
  const fileInput = $<HTMLInputElement>("#skin-file");
  const file = fileInput.files?.[0];
  if (!file) {
    toast("Önce bir PNG skin dosyası seç.", "warn");
    return;
  }
  if (file.size > 4 * 1024 * 1024) {
    toast("Skin dosyası çok büyük (en fazla 4 MB).", "warn");
    return;
  }
  btn.disabled = true;
  try {
    const dataBase64 = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(new Error("Skin dosyası okunamadı."));
      reader.readAsDataURL(file);
    });
    const model = $<HTMLSelectElement>("#skin-model").value;
    skinData = await api<SkinInfo>("save_skin", { dataBase64, model });
    config.skin_model = skinData.model;
    renderSkin();
    fileInput.value = "";
    toast("Skin kaydedildi.");
  } catch (error) {
    toast((error as Error).message, "error");
  } finally {
    btn.disabled = false;
  }
}

async function clearSkin(btn: HTMLButtonElement): Promise<void> {
  btn.disabled = true;
  try {
    skinData = await api<SkinInfo>("clear_skin");
    renderSkin();
    toast("Skin kaldırıldı.");
  } catch (error) {
    toast((error as Error).message, "error");
  } finally {
    btn.disabled = false;
  }
}

/* ------------------------------------------------------------------ */
/* Release notes                                                      */
/* ------------------------------------------------------------------ */

function defaultNotesText(): string {
  return `Ply Launcher v${launcherVersion}

Bu sürümde eklenenler:
• Modrinth entegrasyonu: mod ve mod paketi arama, tek tıkla kurulum
• Mod yönetimi: modları aç/kapat, güncelleme kontrolü ve kaldırma
• Sunucu listesi ve tek tıkla katılma
• Skin yöneticisi
• Discord Rich Presence
• Dünya ve ayar yedekleme / geri yükleme
• Ekran görüntüsü galerisi
• Dil (TR/EN), tema ve güncelleme kanalı (kararlı/beta)
• Sistem tepsisine küçültme
• Sürüm notları ekranı

Önceki sürüm (v0.1.3):
• Hesap avatarı yedeği, Microsoft giriş iptal düzeltmesi
• Bozuk asset index onarımı, config yedekleme
• Mod paketi önbellek yenileme, güncelleme başlatma iyileştirmeleri`;
}

function openNotes(): void {
  const hasUpdate = Boolean(updateInfo?.available);
  $("#notes-version").textContent = hasUpdate
    ? `Yeni sürüm mevcut: v${updateInfo?.version} (mevcut v${launcherVersion})`
    : `Ply Launcher v${launcherVersion}`;
  $("#notes-body").textContent = hasUpdate && updateInfo?.notes.trim() ? updateInfo.notes.trim() : defaultNotesText();
  $("#notes-update-actions").classList.toggle("hidden", !hasUpdate);
  $("#notes-modal").classList.remove("hidden");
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
    language: value("cfg-language") || "tr",
    theme: value("cfg-theme") || "purple",
    update_channel: value("cfg-update_channel") || "stable",
    discord_rpc: $<HTMLInputElement>("#cfg-discord_rpc").checked,
    discord_client_id: value("cfg-discord_client_id").trim(),
    minimize_to_tray: $<HTMLInputElement>("#cfg-minimize_to_tray").checked,
    skin_model: config.skin_model || "classic",
    servers: config.servers,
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
    applyAppearance();
    applyLanguage();
    renderBrand();
    renderSettings();
    renderAccount();
    renderServers();
    void refreshDiscordPresence(gameRunning);
    void checkUpdate(false);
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
    void refreshDiscordPresence(true);
    toast("Oyun başlatıldı. İyi oyunlar!");
  });

  await listen<{ code: number | null }>("game-exited", (event) => {
    setGameRunning(false);
    hideProgress();
    void refreshDiscordPresence(false);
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

  document.querySelectorAll<HTMLElement>("[data-mods-tab]").forEach((btn) => {
    btn.addEventListener("click", () => setModsTab((btn.dataset.modsTab as "installed" | "search") ?? "installed"));
  });
  $("#mods-installed-refresh").addEventListener("click", () => void loadInstalledMods());
  $("#mods-check-updates").addEventListener("click", () => void checkModUpdates(true));
  $("#mods-search-form").addEventListener("submit", (event) => {
    event.preventDefault();
    void searchModrinth();
  });

  $("#servers-join-main").addEventListener("click", () => void launchGame());
  $("#server-add-btn").addEventListener("click", () => void addServer());

  $("#gallery-refresh-btn").addEventListener("click", () => void loadScreenshots());

  $("#backup-refresh").addEventListener("click", () => void loadBackups());
  $("#backup-create").addEventListener("click", () => void createBackup($<HTMLButtonElement>("#backup-create")));

  $("#skin-save").addEventListener("click", () => void saveSkin($<HTMLButtonElement>("#skin-save")));
  $("#skin-clear").addEventListener("click", () => void clearSkin($<HTMLButtonElement>("#skin-clear")));

  $("#notes-btn").addEventListener("click", openNotes);
  $("#notes-install-btn").addEventListener("click", () => {
    $("#notes-modal").classList.add("hidden");
    void installUpdate();
  });

  $<HTMLSelectElement>("#cfg-language").addEventListener("change", (event) => {
    config.language = (event.target as HTMLSelectElement).value;
    applyLanguage();
  });
  $<HTMLSelectElement>("#cfg-theme").addEventListener("change", (event) => {
    config.theme = (event.target as HTMLSelectElement).value;
    applyAppearance();
  });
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

  applyAppearance();
  applyLanguage();
  renderServers();
  setGameRunning(false);

  const versionEl = $("#launcher-version");
  if (isTauri()) {
    try {
      launcherVersion = await api<string>("get_launcher_version");
      versionEl.textContent = `v${launcherVersion}`;
    } catch {
      versionEl.textContent = `v${launcherVersion}`;
    }
  }

  void loadSkin();
  await refreshAccount();
  void loadServerStatus();
  serverTimer = window.setInterval(() => void loadServerStatus(), 60_000);
  void loadNews();
  if (config.modpack_url) void loadModpack();
  void checkUpdate(false);
  void refreshDiscordPresence(false);
  appendLog(`[launcher] ${config.launcher_name} başlatıldı.`);
}

void boot();
