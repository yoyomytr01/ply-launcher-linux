<div align="center">

<img src="src-tauri/icons/icon.png" width="112" alt="Ply Launcher ikonu" />

# Ply Launcher (Linux / Arch)

**Linux ve Arch Linux için Tauri 2 + Rust + TypeScript tabanlı, gömülü modpack destekli Minecraft NeoForge başlatıcısı.**

[![Version](https://img.shields.io/github/v/release/yoyomytr01/ply-launcher-linux?label=S%C3%BCr%C3%BCm&color=2ea44f)](https://github.com/yoyomytr01/ply-launcher-linux/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/yoyomytr01/ply-launcher-linux/total?label=%C4%B0ndirme&color=0969da)](https://github.com/yoyomytr01/ply-launcher-linux/releases)
![Platform](https://img.shields.io/badge/Platform-Linux%20(AppImage%20%E2%80%A2%20Arch%20PKGBUILD)-1793D1)
![Stack](https://img.shields.io/badge/Altyap%C4%B1-Tauri%202%20%E2%80%A2%20Rust%20%E2%80%A2%20TS-DEA584)
![Minecraft](https://img.shields.io/badge/Minecraft-1.21.1%20%2B%20NeoForge-55A630)

**Diğer Platformlar:** [Windows](https://github.com/yoyomytr01/ply-launcher) • [Android](https://github.com/yoyomytr01/ply-launcher-android)

</div>

---

> **Ply Launcher (Linux)**, `acted-tumor.tun.ply.gg` sunucusu ve **Create: Fly High 4.0.0** modpack'i için hazırlanmış yerel Linux masaüstü başlatıcısıdır. İlk çalıştırmada **Java 21**, **Minecraft 1.21.1**, **NeoForge 21.1.243** ve tüm modları otomatik indirip doğrular.

---

## ✨ Özellikler

- **📦 Gömülü Modpack (Create: Fly High 4.0.0):** `create-fly-high-4.0.0.mrpack` uygulama içine gömülüdür; ilk oyunda ~200 mod dosyası (~508 MB) otomatik indirilir ve **SHA1 doğrulaması** yapılır.
- **⚡ Otomatik Kurulum:** Eclipse Temurin JRE 21, Minecraft 1.21.1 ve NeoForge 21.1.243 tek tıkla kurulur.
- **🐧 Doğal Linux Desteği:** Taşınabilir **AppImage** paketiyle tüm yaygın dağıtımlarda çalışır; Arch Linux ve türevleri için hazır **PKGBUILD** içerir.
- **🌐 Tek Tıkla Sunucu Bağlantısı:** `--quickPlayMultiplayer` ile oyuna doğrudan `acted-tumor.tun.ply.gg` sunucusuna bağlanarak giriş yapar.
- **👤 Çift Giriş Modu:** **Offline (yerel kullanıcı adı)** ve **Microsoft (Device Code OAuth)** girişlerini destekler.
- **🔄 Haber Akışı & Güncelleme:** Uzak JSON ile haber duyuruları ve **AppImage** kullanıcıları için uygulama içi otomatik güncelleme desteği *(Arch paketleri `sudo pacman -Syu` ile güncellenir)*.

---

## 📥 İndirme ve Kurulum

### Seçenek 1 — AppImage (Tüm Linux Dağıtımları, Önerilen)

En güncel `Ply-Launcher_0.1.0_amd64.AppImage` (~172 MB) dosyasını [**Releases**](https://github.com/yoyomytr01/ply-launcher-linux/releases/latest) sayfasından indirin ve çalıştırın:

```bash
chmod +x Ply-Launcher_0.1.0_amd64.AppImage
./Ply-Launcher_0.1.0_amd64.AppImage
```

> **Not:** Ubuntu 22.04/24.04 veya FUSE 2'nin varsayılan gelmediği dağıtımlarda AppImage açılmazsa `libfuse2` paketini kurun (Arch'ta `fuse2`).

### Seçenek 2 — Arch Linux Paketi (PKGBUILD ile Kaynaktan)

```bash
# Gerekli sistem paketlerini kur
sudo pacman -S --needed webkit2gtk-4.1 gtk3 libappindicator-gtk3 librsvg xdg-utils rust nodejs npm patchelf

# Kaynak arşivini hazırlayıp paketi derle ve kur
cd packaging/arch
./make-source.sh
makepkg -si
```

Kurulum sonrasında sistem genelinde `ply-launcher` komutu ve masaüstü menü girdisi eklenir.

---

## 💻 Sistem Gereksinimleri

| Bileşen | Minimum / Önerilen |
| --- | --- |
| **Mimari** | Linux `x86_64` (amd64) |
| **Kütüphaneler** | `webkit2gtk-4.1`, `gtk3`, AppImage için `fuse2` / `libfuse2` |
| **RAM** | En az 8 GB sistem belleği *(oyun için 6144 MB ayrılması önerilir)* |
| **Depolama** | Kurulum + modpack + oyun verileri için ~4 GB boş alan |
| **Ağ** | İlk kurulum ve sunucu bağlantısı için internet |

---

## ⚙️ Yapılandırma ve Veri Klasörleri

Tüm launcher verileri kullanıcının XDG veri dizininde tutulur:

```text
~/.local/share/PlyLauncher/
├── config.json      # RAM, JVM, hesap, sunucu ve manifest ayarları
├── runtime/         # Otomatik indirilen Temurin JRE 21
└── minecraft/       # Minecraft 1.21.1, NeoForge, mods, saves, config
```

### Uzak Manifest, Haber ve Güncelleme Şablonları

- **`modpack.example.json`** — Harici `.mrpack` veya eski JSON mod manifest tanımları
- **`news.example.json`** — Başlatıcı ana ekranı duyuru/yama notu akışı
- **`update.example.json`** — AppImage otomatik güncelleme kontrolü
- **`config.example.json`** — `ramMb` (`6144`), `serverHost`, `manifestUrl`, `newsUrl`, `updateUrl` ayarları

### Microsoft Girişi (İsteğe Bağlı Azure Yapılandırması)

1. [Azure Portal → App registrations](https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade) üzerinden yeni bir uygulama oluşturun.
2. **Supported account types:** *Personal Microsoft accounts only* seçin.
3. **Authentication → Advanced settings → Allow public client flows:** **Yes** yapın.
4. Oluşan **Application (client) ID** değerini launcher ayarlarındaki **Microsoft Client ID** alanına yapıştırın.

---

## 🛠️ Kaynaktan Derleme (`deb` + `AppImage`)

```bash
# Bağımlılıkları yükle
npm install

# Geliştirme modunda çalıştır
npm run tauri dev

# Üretim paketlerini (deb + AppImage) üret
./build-linux.sh
```

Üretilen paketler `src-tauri/target/release/bundle/` altında oluşturulur.

---

## 📁 Proje Yapısı

```text
ply-launcher-linux/
├── README.md
├── build-linux.sh              # Linux deb + AppImage derleme betiği
├── index.html                  # Tauri uygulama giriş HTML'i
├── package.json                # Vite + Tauri CLI betikleri
├── tsconfig.json               # TypeScript yapılandırması
├── vite.config.ts              # Vite derleme yapılandırması
├── config.example.json         # Örnek kullanıcı yapılandırması
├── modpack.example.json        # Örnek modpack manifesti
├── news.example.json           # Örnek haber akışı
├── update.example.json         # Örnek güncelleme manifesti
├── packaging/
│   └── arch/
│       ├── PKGBUILD            # Arch Linux paket tanımı
│       └── make-source.sh      # Kaynak tarball oluşturucu
├── public/                     # Statik arayüz varlıkları
├── src/
│   ├── main.ts                 # Arayüz mantığı ve Tauri IPC çağrıları
│   └── styles.css              # Başlatıcı arayüz stilleri
└── src-tauri/
    ├── Cargo.toml              # Rust bağımlılıkları
    ├── tauri.conf.json         # Tauri pencere, bundle ve kaynak ayarları
    ├── capabilities/           # Tauri v2 izin tanımları
    ├── icons/                  # Uygulama ikonları (.png)
    ├── resources/
    │   └── create-fly-high-4.0.0.mrpack
    └── src/                    # Rust backend (indirme, SHA1, Java/NeoForge, launch)
```

---

## 📌 Notlar ve Krediler

- **Altyapı:** [Tauri 2](https://tauri.app/) + Rust + TypeScript
- **Java Runtime:** [Eclipse Temurin JRE 21](https://adoptium.net/)
- **Mod Yükleyici:** [NeoForge](https://neoforged.net/) (Minecraft `1.21.1`)
- **Gömülü Modpack:** Create: Fly High `4.0.0`

---

## 🐛 Sorun Bildirimi

Hata karşılaşırsanız [Issues](https://github.com/yoyomytr01/ply-launcher-linux/issues) üzerinden dağıtım adınızı, kurulum türünü (AppImage / PKGBUILD) ve terminal/log çıktısını paylaşabilirsiniz.

---

<div align="center">

**Ply Launcher** • *Linux & Arch Linux için hazırlandı*

</div>
