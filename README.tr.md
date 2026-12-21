<p align="center">
  <img src="docs/screenshots/hero.png" alt="Swapbar: açık ve koyu temada menü çubuğu popover'ı; paket etiketleri, 5h ve Fable kotaları ve token maliyetiyle dört Claude hesabı">
</p>

<p align="center">
  Tüm Claude ve Codex hesaplarının kotası tek bakışta, hesap değiştirmek tek tık.<br>
  <a href="https://github.com/realiti4/claude-swap"><code>claude-swap</code></a> (cswap) için macOS menü çubuğu ve Windows sistem tepsisi uygulaması.
</p>

<p align="center">
  <a href="https://github.com/afatmustafa/swapbar/releases/latest"><img src="https://img.shields.io/github/v/release/afatmustafa/swapbar" alt="Latest release"></a>
  <a href="https://github.com/afatmustafa/swapbar/releases"><img src="https://img.shields.io/github/downloads/afatmustafa/swapbar/total" alt="Downloads"></a>
</p>

<p align="center">
  <a href="https://github.com/afatmustafa/swapbar/releases/latest"><b>İndir</b></a> ·
  <a href="https://swapbar.afat.me">Web sitesi</a> ·
  <a href="README.md">English</a> | <b>Türkçe</b>
</p>

<p align="center">
  <img src="docs/screenshots/popover.png" width="864" alt="Açık ve koyu temada Swapbar popover'ı: Claude / Codex seçimi, 5h, 7d ve Fable kota çubuklarıyla dört Claude hesabı, hesap ve model bazında bugünkü ve 30 günlük maliyet">
</p>

Swapbar tüm cswap hesaplarının 5h, 7d ve model bazlı (Fable) kotalarını tek bakışta gösterir, tek tıkla hesap değiştirir ve Claude Code transkriptlerinden token ve maliyet özeti çıkarır. [codex-auth](https://github.com/Loongphy/codex-auth) ile aynısını Codex hesaplarınız için de yapar; kullanım ayrıntıları penceresi 90 güne kadar geriye bakar.

## Özellikler

- **API anahtarları.** **Ayarlar › Hesaplar › API anahtarı ekle…** seçeneğini veya kurulum asistanını kullanın. Anthropic Console anahtarınızı maskeli alana yapıştırın. Swapbar anahtarı standart girdiden `cswap add-token -` komutuna iletir. cswap anahtarı çevrimiçi doğrulamadan ayrı bir hesap olarak kaydeder. Hesaplar bölümünden adını değiştirebilirsiniz. API kullanımı ayrıca ücretlendirilir.
- **API bakiyesi ve bütçesi.** API hesabında **Bakiye gir** ile [Console’daki](https://platform.claude.com/spending/billing) güncel USD tutarını kaydedin. Swapbar 30 gün boyunca bu cihazda hesaba atfedilen tahmini Claude Code harcamalarını düşer. Yükleme veya başka cihazdaki harcamalardan sonra tutarı güncelleyin. **Aylık bütçe** yerel takvim ayını izler. Düşük kota bildirimleri açıksa seçtiğiniz eşikte ve bütçenin tamamı harcandığında uyarı alırsınız. Harcamayı durduran limiti [Console’da](https://platform.claude.com/spending/spend-limits) ayarlayın. Bakiye veya bütçeyi silmek için ilgili alanı boş kaydedin.
- **Kurulum asistanı.** İlk açılışta Swapbar, Claude Code ve claude-swap'ın kurulu olup olmadığına bakar, claude-swap eksikse `uv` ile kurar (gerekirse önce `uv`'yi de kurar) ve hesaplarınızı tek tek ekler: her hesap tarayıcıda `claude auth login` ile giriş yapar, cswap girişi saklar ve Claude Code kullandığı hesaba geri döner.
- **Tüm hesaplar tek bakışta.** Her hesap için paketi (Max 20x, Max 5x, Pro, Team Premium/Standard), 5h, 7d ve model bazlı (Fable) çubuklar ve sıfırlanmaya kalan süre; varsa harcama limiti de (ör. "$13.50 / $50.00"). Sadece kullanıma göre faturalanan hesaplarda (bazı Enterprise hesapları gibi) kota bu harcama limitidir. Çubuk düşük kota seviyesinde (varsayılan %15 kalan) kırmızıya, bunun 25 puan üstünde sarıya döner.
- **Tek tıkla geçiş.** Pasif bir hesaba tıklamak `cswap switch` çalıştırır. Aktif hesap **current**, otomatik rotasyon dışındaki hesaplar **paused** olarak işaretlenir.
- **Tempo uyarıları.** Bir hesap bir pencereyi çok hızlı harcıyorsa, çubuktaki işaret eşit tempoda nerede olması gerektiğini gösterir; pencere sıfırlanmadan bitecekse satır ne zaman biteceğini söyler. Aktif hesap için pencere başına bir bildirim gelir.
- **Geçiş önerisi.** Aktif hesabın en dar penceresi düşük kota seviyesine (varsayılan %15 kalan) inince, en çok kotası kalan hesabı gösteren bir banner çıkar ve tek tıkla o hesaba geçilir. Bu hesap listede **suggested** olarak işaretlenir.
- **Bildirimler.** Aktif hesabın kotası azalınca en uygun hesaba geçmek için **Switch** butonlu bir bildirim, tükenmiş bir hesabın kotası sıfırlanınca ayrı bir bildirim, bir hesabın kayıtlı girişinin süresi dolmadan 3 gün önce de bir uyarı gelir (claude-swap 0.27+); hesabın satırında **Yeniden giriş yap** çıkar.
- **Kullanım neden yok.** cswap bir hesabın kullanımını alamayınca satır nedenini ve ne zaman yeniden deneyeceğini söyler: "kullanım alınamadı: istek sınırı · yeniden deneme 14:32" (claude-swap 0.27+).
- **Codex hesapları.** [codex-auth](https://github.com/Loongphy/codex-auth) kuruluysa (`npm install -g @loongphy/codex-auth` ya da Codex sekmesindeki **Kur**) popover'ın üstünde **Claude / Codex** seçimi çıkar ve Codex sekmesi Codex hesaplarını 5h ve haftalık kotalarıyla listeler. Geçmek için birine tıklayın. Geçişten sonra Swapbar, yürüyen bir Codex işi kalmayınca Codex'in arka plan servisini yeniden başlatır, yani süren iş kesilmez; limitin durdurduğu konuşmalara da yeni hesapta devam etmesini yazar (ikisi de Ayarlar › Otomatik geçiş › Codex'ten kapatılabilir). codex-auth ve Codex kayıtları yoksa sekme seçimi görünmez; popover'ın geri kalanı aynı kalır, yalnızca alt kısımda **Kullanım** ve Kullanım başlığında **Ayrıntılar ›** eklenir. Bildirimler ve menü çubuğu ikonunun yanındaki sayı Codex'i de kapsayabilir (Ayarlar › Menü Çubuğu, Windows'ta Sistem Tepsisi, › **Codex kotasını da göster**); Windows'ta tepsi ikonu Claude'un sayısını göstermeye devam eder, Codex kotası ipucuna girer.
- **Codex kota kaynağı.** Varsayılan olarak Swapbar Codex kotasını codex-auth'un son görüntüsünden ve Codex'in kendi kayıtlarından okur, OpenAI'dan hiçbir şey istemez. **Codex kotasını OpenAI sunucularından al** (Ayarlar › Hesaplar › Codex) açılınca kota her zaman güncel olur ve diğer makineleri de kapsar, ama ChatGPT giriş token'ınızı OpenAI'a gönderir; codex-auth bunun OpenAI'ın kullanım koşullarına aykırı sayılabileceği konusunda uyarıyor. Varsayılan olarak kapalıdır.
- **Kullanım ayrıntıları.** Popover'ın Kullanım başlığındaki **Ayrıntılar ›** (ya da alt kısımdaki **Kullanım**, Windows'ta tepsi ikonunun menüsü) bir pencere açar: Bugün, 7, 30 ya da 90 gün için API fiyatlarıyla maliyet, token, istek ve cache payı; Claude ya da Codex seçilebilir; hesap ve projeye göre süzülür. Hesaba göre günlük maliyet, model, hesap ve proje dökümü, haftanın günü ve saate göre ısı haritası ve token dağılımı vardır. Swapbar bunun için 90 günlük kullanımı saklar.
- **Geçişten sonra Remote Control (deneysel).** Hesap değişince Claude Code oturumun Remote Control'ünü kapatır. Ayarlar › Otomatik geçiş › **Remote Control'ü geri aç** açıkken Swapbar, bağlantısı düşen oturumlara `/remote-control` yazar; her biri yeni hesap altında yeni bir oturum olarak geri gelir. macOS'ta Terminal'deki, Windows'ta konsoldaki oturumlarda çalışır, açık bir pencereye yazmaz ve hesap bazında kapatılabilir. Varsayılan olarak kapalıdır.
- **Global kısayollar.** `⌃⌥S` her uygulamadan Swapbar'ı açar; `⌃⌥⇧S` en çok kotası kalan hesaba geçer. Erişilebilirlik izni gerekmez.
- **Güncelleme kontrolü.** Swapbar açılışta ve 6 saatte bir GitHub'da yeni sürüm arar; yeni sürüm varsa **Download** banner'ı gösterir. PyPI'da yeni bir claude-swap sürümü de arar; **Güncelle** `cswap upgrade` çalıştırır.
- **Menü çubuğunda kota.** Swapbar ikonunun yanında aktif hesabın kotası `5h` ya da `5h · 7d` olarak, kalan veya kullanılan şeklinde görünür.
- **Token ve maliyet özeti.** Bugün ve son 30 gün için maliyet, token, istek, output ve cache read toplamları, hesap bazında (cswap'ın geçiş log'u, `cswap run` oturumları ve her profilin giriş yaptığı hesaptan çıkarılır) ve model bazlı maliyet dökümü ve input / cache read / cache write / output dağılım çubuğu.
- **Türkçe ve İngilizce.** Sistem dilini izler; Ayarlar › Genel'den biri seçilebilir.
- **Açık ve koyu tema.** Sistem görünümünü izler; Ayarlar'dan Açık ya da Koyu olarak sabitlenebilir.
- **Küçük ve yerel.** Rust ve [gpui](https://crates.io/crates/gpui) (Zed'in UI framework'ü). Apple Silicon ve Intel için tek universal binary, yaklaşık 4 MB.

## Codex ve kullanım ayrıntıları

<p align="center">
  <img src="docs/screenshots/popover-codex.png" width="864" alt="Açık ve koyu temada popover'ın Codex sekmesi: paket etiketleri, 5h ve haftalık kota çubuklarıyla üç Codex hesabı ve OpenAI API fiyatlarıyla Codex kullanımı">
</p>

**Codex** sekmesi codex-auth'un bildiği hesapları 5h ve haftalık kotalarıyla listeler; geçmek için birine tıklayın. Kullanım bölümü Codex'in kendi kayıtlarını OpenAI'ın API fiyatlarıyla hesaplar.

<p align="center">
  <img src="docs/screenshots/details.png" alt="Kullanım ayrıntıları penceresi: açık temada Claude, koyu temada Codex; her birinde 30 günlük hesaba göre maliyet, model, hesap ve proje dökümü ve haftanın günü ve saate göre ısı haritası">
</p>

**Ayrıntılar ›** kullanım ayrıntıları penceresini açar: Bugün, 7, 30 ya da 90 gün için maliyet, token, istek ve cache payı; Claude ya da Codex, hesap ve projeye göre süzülür ve bir önceki dönemle karşılaştırılır.

## Ayarlar

Popover'daki **Settings…** ile açılır. Tercihler `~/.config/swapbar/settings.json` dosyasında tutulur (Windows'ta `%APPDATA%\Swapbar\settings.json`).

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/settings-general-dark.png" alt="Koyu temada General ayarları"></td>
    <td width="50%"><img src="docs/screenshots/settings-menubar.png" alt="Menu Bar ayarları"></td>
  </tr>
  <tr>
    <td><b>General:</b> tema (System / Light / Dark), dil (Sistem / English / Türkçe), girişte başlat (LaunchAgent), yenileme aralıkları, kullanım bölümünü göster/gizle.</td>
    <td><b>Menu Bar</b> (Windows'ta System Tray): yüzde modu (kalan / kullanılan), ikon yanındaki başlık (yalnız ikon / 5h / 5h · 7d), 7 gün penceresi, model limitleri, reset zamanları; Codex varsa <b>Codex kotasını da göster</b>.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/settings-accounts.png" alt="Accounts ayarları"></td>
    <td><img src="docs/screenshots/settings-auto.png" alt="Auto-switch ayarları"></td>
  </tr>
  <tr>
    <td><b>Accounts:</b> hesap ekle, yeniden adlandır (<code>cswap alias</code>), sırala (<code>cswap swap</code>), bozuk girişi yenile, kaldır; her hesabı menüde göster/gizle, otomatik rotasyona dahil et (<code>cswap enable/disable</code>). Codex varsa üstteki Claude / Codex sekme seçimi Codex hesaplarını (<code>codex-auth</code>) gösterir: yeniden adlandırma, sıralama, yeniden giriş, kaldırma, ekleme, hesap başına geçiş eşiği ve otomatik rotasyon, ayrıca Codex kotasını OpenAI sunucularından alma anahtarı.</td>
    <td><b>Auto-switch:</b> cswap'ın <code>autoswitch.*</code> ayarları (<code>cswap config set</code>), varsayılanlara dönüş. <b>Switch automatically</b> açıkken Swapbar her yenilemede bir <code>cswap auto</code> turu çalıştırır; hesap başına geçiş noktası Accounts sayfasında ayarlanır.</td>
  </tr>
</table>

## Kurulum

### Homebrew

```sh
brew install --cask afatmustafa/tap/swapbar
```

Cask, Swapbar'ı Uygulamalar klasörüne kurar; `brew upgrade --cask swapbar` ile güncellenir. İlk açılışta kurulum asistanı gerekirse [`claude-swap`](https://github.com/realiti4/claude-swap)'ı kurar ve hesaplarınızı ekler.

### İndirme

1. [Son sürümden](https://github.com/afatmustafa/swapbar/releases/latest) `Swapbar.dmg` dosyasını indirin ve Swapbar'ı Applications klasörüne sürükleyin.
2. Swapbar'ı açın. İkonu menü çubuğunda belirir; claude-swap ya da hesaplar eksikse kurulum asistanı açılır. Hesaplara giriş için [Claude Code](https://claude.com/claude-code) gerekir.

Swapbar `cswap`'ı `~/.local/bin/cswap`, `/opt/homebrew/bin/cswap` ve `/usr/local/bin/cswap` konumlarında arar. Başka bir yol için `CSWAP_BIN` tanımlayın (`claude` ve `uv` için `CLAUDE_BIN` ve `UV_BIN` aynı şekilde çalışır).

0.1.1 ve sonraki sürümler Developer ID ile imzalı ve Apple tarafından notarize edilmiştir; Swapbar çift tıklayınca açılır. 0.1.0 öyle değildir: macOS ilk açılışı engeller, Sistem Ayarları → Gizlilik ve Güvenlik altındaki **Yine de Aç** ile izin verirsiniz.

Girişte başlatmak için Ayarlar'da **Launch at login** seçeneğini açın.

### Kaynaktan derleme

```sh
./scripts/bundle.sh                    # release derler, target/Swapbar.app üretir
./scripts/bundle.sh --universal        # arm64 + x86_64
./scripts/dmg.sh                       # paketten target/Swapbar.dmg üretir
cp -R target/Swapbar.app /Applications/
```

Gereksinimler:

- Rust toolchain
- Xcode. gpui `runtime_shaders` özelliğiyle derlenir, bu yüzden Metal toolchain gerekmez.

### Windows

Swapbar Windows 10 ve 11'de de sistem tepsisinde çalışır.

1. [Son sürümden](https://github.com/afatmustafa/swapbar/releases/latest) `Swapbar-windows-x64.zip` dosyasını indirin, istediğiniz yere açın ve `Swapbar.exe`'yi çalıştırın. Exe henüz kod imzalı olmadığı için SmartScreen önce sorabilir: **Ek bilgi › Yine de çalıştır**.
2. Windows 11 yeni tepsi ikonlarını saatin yanındaki **^** okunun altına koyar. Hep görünsün diye Swapbar'ı görev çubuğuna sürükleyin.

Kurulum asistanı aynı şekilde çalışır: claude-swap'ı `uv` ile kurar (`uv` yoksa onu da Astral'ın PowerShell betiğiyle). Swapbar `cswap.exe`'yi `%USERPROFILE%\.local\bin` içinde ve `PATH`'te, Claude Code'u da `claude.exe` ya da npm'in `claude.cmd`'si olarak arar.

Windows'ta farklı olanlar:

- **Tepsi ikonu.** Tepsi ikonunun yanında yazıya yer olmadığından, **İkondaki sayı** açıkken logonun yerine aktif hesabın 5h yüzdesi görünür. 5h ve 7d değerleri için üzerine gelin. Tıklayınca Swapbar açılır; sağ tıkta Aç, Ayarlar ve Çık vardır.
- **Bildirimler** tepsi ikonundan gelir ve henüz **Geç** butonu yoktur. Tıklayınca Swapbar açılır; geçiş önerisi orada tek tık uzaklıktadır.
- **Kısayollar** `Ctrl+Alt+S` ve `Ctrl+Alt+Shift+S`'dir.
- **Girişte başlat**, Swapbar'ı `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` anahtarına ekler. Ayarlar ve önbellekler `%APPDATA%\Swapbar` altındadır.

Kendiniz derlemek için Rust'ı ve Visual Studio Build Tools'u (MSVC ve Windows SDK) kurun, sonra:

```powershell
cargo build --release                  # target\release\swapbar.exe
./scripts/package-windows.ps1          # target\Swapbar-windows-x64.zip
python scripts/ico.py                  # AppIcon.icns'ten assets\AppIcon.ico (Pillow gerekir)
```

## Nasıl çalışır

| Veri | Kaynak |
|---|---|
| Hesaplar, 5h/7d/Fable kotaları | `cswap list --json`, 60 saniyede bir. Anthropic usage API'sini cswap kendisi çağırır. Bu endpoint hesap başına saatte yaklaşık 30 istekle sınırlı olduğu için sorgu sıklığını cswap yönetir. |
| Hesap değiştirme | `cswap switch <n> --json` |
| Token ve maliyet | `~/.claude/projects/**/*.jsonl`, ayrıca `CLAUDE_CONFIG_DIR`, `~/.claude-*` profilleri ve cswap oturum dizinleri. Kayıtlar `message.id:requestId` ile tekilleştirilir, 2 dakikada bir artımlı taranır. |
| Fiyatlar | Gömülü tablo ve üzerine [models.dev](https://models.dev/api.json) verisi (24 saat önbellek). 1h cache write = 2× input, 5m cache write = 1.25× input. |

Önbellekler `~/.config/swapbar/` altındadır (`usage-cache-v5.json`, `codex-usage-cache-v2.json`, `model-rates-v2.json`; Windows'ta `%APPDATA%\Swapbar\`). Her önbellek sürümünün kendi dosyası vardır; aynı makinedeki iki Swapbar sürümü birbirinin önbelleğini silmez, yeni sürüm de artık olmayan kayıtların geçmişini korur.

Maliyet rakamları API liste fiyatlarına göre tahmindir, abonelik faturanız değildir.

Swapbar Anthropic'e doğrudan bağlanmaz. Kotalar cswap'tan gelir, kullanım Mac'inizdeki transkriptlerden okunur.

## Geliştirme

```sh
cargo run                                          # menü çubuğundaki Swapbar ikonuna tıklayın
SWAPBAR_OPEN=1 cargo run                           # popover'ı açılışta göster
SWAPBAR_SETTINGS=1 SWAPBAR_PAGE=about cargo run    # ayar penceresini belirli sayfada aç
SWAPBAR_DEBUG=1 cargo run                          # geometri ve tarama logları
cargo run -- --scan                                # GUI'siz: token ve maliyet özetini yazdır
./scripts/icon.sh                                  # assets/AppIcon.icns'i AppIcon.svg'den yeniden üret
```

`SWAPBAR_PAGE` şu değerleri alır: `menubar`, `accounts`, `auto`, `about`. Diğer değerler General sayfasını açar.

Popover ve ayar ekran görüntülerinde demo hesaplar ve üretilmiş transkriptler kullanıldı. Üstteki görseldeki kullanım ve kota rakamları temsilidir.

### Dosyalar

- `src/main.rs`: uygulama durumu, zamanlayıcılar, pencere açma/kapama, menü çubuğu başlığı
- `src/statusbar.rs`: NSStatusItem (cocoa), tıklama geri çağrısı, ekran geometrisi
- `src/cswap.rs`: cswap köprüsü (`list`, `switch`, `add`, `remove`, `alias`, `swap`)
- `src/setup.rs`: `claude`/`cswap`/`uv`/`brew` tespiti, claude-swap kurulumu, `claude auth login`
- `src/onboarding.rs`: kurulum asistanı penceresi
- `src/i18n.rs`: İngilizce/Türkçe metinler (`l()`, `lf!`) ve cswap zaman metinlerinin Türkçesi
- `src/dialog.rs`: native NSAlert onay ve metin girişi
- `src/advice.rs`: geçiş önerisi, tempo, bildirim olayları
- `src/remote.rs`: geçişten sonra Remote Control'ü geri açma: Claude Code ekranını okuma, yazmanın güvenli olup olmadığına karar verme, izleme ve günlüğü
- `src/terminal_app.rs`: AppleScript ile Terminal sekmelerini okuma ve yazma (macOS); Windows konsolları için aynısını `src/win/console.rs` yapar
- `src/usage.rs`: JSONL tarayıcı, önbellek, dönem özetleri
- `src/pricing.rs`: model fiyatları
- `src/assets.rs`: gömülü SVG ikonlar (AssetSource)
- `src/theme.rs`: açık/koyu görünüm
- `src/ui.rs`: popover arayüzü
- `src/settings.rs`: tercih modeli, LaunchAgent
- `src/settings_ui.rs`: ayar penceresi ve About sayfası
- `src/win/`: `statusbar`, `dialog`, `notify`, `hotkey` ve `theme` modüllerinin Windows sürümleri (tepsi ikonu, görev diyalogları, tepsi bildirimleri, RegisterHotKey) ve bunların mesajlarını alan gizli pencere
- `build.rs`, `assets/windows/swapbar.rc`: Windows'ta exe'nin ikonu ve sürüm bilgisi

### Web sitesi

Tanıtım sayfası ayrı bir repoda duruyor: `swapbar-website`.

## Katkılar

İkonlar [Hugeicons](https://hugeicons.com/?via=afat) stroke-rounded (MIT, `assets/icons/` altında). Hesap verisi ve geçiş [claude-swap](https://github.com/realiti4/claude-swap) üzerinden.

[Mustafa Afat](https://afat.me) tarafından yapıldı.
