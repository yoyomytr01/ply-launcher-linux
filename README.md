# Ply Launcher (Linux)

`acted-tumor.tun.ply.gg` sunucusu için Tauri + Rust + TypeScript ile yazılmış özel Minecraft launcher'ı.

> **Linux sürümü.** Windows sürümü ayrı repodadır:
> [ply-launcher](https://github.com/yoyomytr01/ply-launcher)

## Özellikler

- **Offline giriş** (kullanıcı adı ile) ve **Microsoft hesabı ile giriş** (device code akışı)
- Minecraft **1.21.1** ve **NeoForge 21.1.243** otomatik kurulumu
- Gerekli **Java 21**'i bulma, yoksa Temurin JRE 21'i otomatik indirme
- **Create: Fly High 4.0.0** mod paketi kurulumla birlikte gelir; Modrinth `.mrpack` ve eski JSON manifest desteği
- **Haber/duyuru** akışı (uzaktan JSON, hata durumunda yerel duyurular)
- **Otomatik güncelleme** kontrolü; Linux'ta AppImage güncellemesi
- Sunucu durumu, oyun konsolu, RAM/Java/oyun klasörü ayarları

## Gereksinimler

**Arch Linux**
- `webkit2gtk-4.1`, `gtk3`, `libappindicator-gtk3`, `librsvg`, `xdg-utils`
- `rust`, `nodejs`, `npm`, `patchelf`
- Java 21 gerekmez; launcher yoksa Temurin 21'i indirir.

## Geliştirme

```bash
npm install
npm run tauri dev
```

Sadece arayüzü denemek için:

```bash
npm run dev
```

## Derleme

### Arch Linux üzerinde derleme

Linux çıktısı Windows'ta üretilemez; Arch Linux makinesinde veya Arch tabanlı bir
konteynerde derlenmelidir.

```bash
sudo pacman -S --needed base-devel rust nodejs npm webkit2gtk-4.1 \
  libappindicator-gtk3 librsvg patchelf

chmod +x build-linux.sh
./build-linux.sh
```

Çıktılar:

- AppImage: `src-tauri/target/release/bundle/appimage/`
- Debian paketi: `src-tauri/target/release/bundle/deb/`

AppImage'ı çalıştırmak için:

```bash
chmod +x "src-tauri/target/release/bundle/appimage/Ply Launcher_0.1.0_amd64.AppImage"
./"src-tauri/target/release/bundle/appimage/Ply Launcher_0.1.0_amd64.AppImage"
```

#### Arch paketi (PKGBUILD)

`packaging/arch` altındaki paket, Tauri'nin ürettiği `.deb` içeriğini Arch
paketine dönüştürür:

```bash
cd packaging/arch
chmod +x make-source.sh
./make-source.sh
makepkg -si
```

`makepkg` root olarak çalıştırılmamalıdır. İlk derleme Cargo ve npm bağımlılıklarını
indirdiği için internet bağlantısı gerektirir. Paket adı: `ply-launcher`.

> `PKGBUILD` içindeki `url` alanını kendi proje adresinizle değiştirebilirsiniz.

## Microsoft girişi kurulumu

1. [Azure Portal](https://portal.azure.com) → **Microsoft Entra ID** → **App registrations** → **New registration**.
2. Desteklenen hesap türü: **Personal Microsoft accounts only** (launcher `consumers` endpoint'ini kullanır).
3. Kaydettikten sonra **Authentication** → **Allow public client flows** = **Yes**.
4. **Application (client) ID** değerini kopyalayıp launcher'da **Ayarlar → Microsoft Client ID** alanına yapıştır.

Client secret gerekmez. Microsoft hesabında **Minecraft: Java Edition** satın alınmış olmalıdır.

## Veri klasörleri

| Ne | Windows | Linux |
| --- | --- | --- |
| Ayarlar | `%APPDATA%\PlyLauncher\config.json` | `~/.local/share/PlyLauncher/config.json` |
| Hesap | `%APPDATA%\PlyLauncher\account.json` | `~/.local/share/PlyLauncher/account.json` |
| Oyun | `%APPDATA%\PlyLauncher\game` | `~/.local/share/PlyLauncher/game` |
| Java | `%APPDATA%\PlyLauncher\runtime` | `~/.local/share/PlyLauncher/runtime` |
| Gömülü paket | Kurulum klasörü `resources\...` | `/usr/lib/ply-launcher/resources/...` veya AppImage yanı |

`game_dir` boşsa oyun klasörü yukarıdaki varsayılan konumdur. `account.json`
Microsoft yenileme anahtarı içerir; paylaşmayın.

## Ayarlar

Arayüzdeki **Ayarlar** ekranından tüm alanlar düzenlenebilir. Varsayılanlar `config.example.json` dosyasındadır:

- `server_address`: sunucu adresi (varsayılan `acted-tumor.tun.ply.gg`)
- `minecraft_version` / `loader` / `loader_version`: sürüm bilgileri
- `modpack_url`: mod paketi kaynağı (`bundled:create-fly-high`, `.mrpack` URL'si, yerel `.mrpack` yolu veya eski JSON manifest adresi)
- `news_url`: haber JSON adresi
- `update_url`: güncelleme manifest adresi
- `microsoft_client_id`: Azure uygulama kimliği
- `ram_mb`: ayrılacak RAM (1024–16384). Create: Fly High için 6144 MB önerilir.
- `java_path`: boş bırakılırsa otomatik bulunur
- `game_dir`: boş bırakılırsa platforma göre `%APPDATA%\PlyLauncher\game` veya `~/.local/share/PlyLauncher/game`

## Mod paketi

Varsayılan olarak **Create: Fly High 4.0.0** paketi uygulamaya gömülüdür
(`bundled:create-fly-high`). İlk oyunda 200 dosya (yaklaşık 508 MB) indirilir,
SHA1 ile doğrulanır; `overrides/` içindeki config ve KubeJS dosyaları oyun
klasörüne çıkarılır. Paket sürümü değiştiğinde eski paket dosyaları temizlenir.

Alternatif kaynaklar:

- `https://ornek.example.com/paket.mrpack`: Modrinth `.mrpack` adresi
- `C:\yol\paket.mrpack`: yerel `.mrpack` dosyası
- Eski JSON manifest adresi (`modpack.example.json`)

Modrinth `.mrpack` dosyası `modrinth.index.json`, `overrides/` ve
`client-overrides/` içerir; launcher dosyaları `path` alanına göre oyun
klasörüne yerleştirir ve `hashes.sha1` ile doğrular.

### Eski JSON manifest biçimi

`modpack_url` bir HTTPS adresinde JSON döndürürse (`modpack.example.json`):

```json
{
  "name": "Ply Sunucu Paketi",
  "version": "1.0.0",
  "minecraft": "1.21.1",
  "neoforge": "21.1.243",
  "delete_obsolete": true,
  "mods": [
    {
      "name": "ornek-mod-1.0.0.jar",
      "url": "https://ornek.example.com/mods/ornek-mod-1.0.0.jar",
      "sha1": "0123456789abcdef0123456789abcdef01234567"
    }
  ]
}
```

- `name`: mods klasörüne yazılacak dosya adı (`*.jar`). URL'den de türetilebilir.
- `sha1`: önerilir; mevcut dosyalar doğrulanır, indirilen dosyalar tekrar kontrol edilir.
- `delete_obsolete`: launcher'ın daha önce kurduğu ve manifestten çıkarılan modları siler (kullanıcıya ait bilinmeyen dosyalara dokunmaz). Varsayılan `true`.
- Dizi biçiminde (`[ { ... } ]`) sade bir mod listesi de kabul edilir.

Launcher, mod paketini her oyun başlatmasında sunucuya bağlanmadan önce eşitler. Eşitleme başarısız olursa mevcut dosyalarla devam edilir ve konsola uyarı yazılır.

## Haberler

`news_url` boşsa veya adres yanıt vermezse yerel duyurular gösterilir (`news.example.json`):

```json
{
  "items": [
    {
      "title": "Yeni sezon",
      "body": "Detaylar Discord'da.",
      "date": "2026-12-11",
      "tag": "Duyuru",
      "url": "https://example.com/haber/1",
      "image": "https://example.com/gorsel.png"
    }
  ]
}
```

Düz dizi, `{"items": [...]}`, `{"news": [...]}` ve `{"announcements": [...]}` biçimleri desteklenir.

## Güncelleme

`update_url` bir JSON manifest döndürmelidir (`update.example.json`):

```json
{
  "version": "0.1.1",
  "notes": "Hata düzeltmeleri.",
  "url": "https://ornek.example.com/updates/Ply-Launcher_0.1.1_x64-setup.exe"
}
```

Sürüm numarası `0.1.0` biçiminde karşılaştırılır. Güncelleme varsa kenar çubuğunda **Güncelle** düğmesi görünür.

Linux'ta otomatik güncelleme yalnızca **AppImage** sürümünde desteklenir; indirilen
yeni AppImage çalışan dosyanın üzerine yazılır ve launcher yeniden başlatılır.
Arch paketiyle (pacman/AUR) kurulan sürümler `sudo pacman -Syu` ile güncellenmelidir.
Linux için `update_url` ayrı bir AppImage adresi döndürmelidir.

## Notlar

- Offline giriş yalnızca `online-mode=false` olan sunucularda çalışır.
- NeoForge ilk kurulumda resmi yükleyiciyi indirir ve birkaç dakika sürebilir.
- Oyun, ayarlardaki sunucu adresine `--quickPlayMultiplayer` ile doğrudan bağlanır.
- Path ayırıcıları Windows'ta `;`, Linux'ta `:` olarak otomatik seçilir; sınıf yolu ve
  LWJGL native dosyaları platforma göre çözülür.
