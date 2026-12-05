# LiteBox

**macOS için sanal makinesiz (Zero-VM), ultra düşük RAM tüketimli, Native (SwiftUI + Rust) Docker & OrbStack alternatifi.**

[English Documentation](README.md) · [Tanıtım Sitesi](https://litebox.andacbasaran.com/) · [macOS İndir (.dmg)](https://github.com/Andacbasaran/LiteBox/releases/latest) · [Değişiklik Günlüğü](CHANGELOG.md)

<p align="center">
  <img src="assets/ui-dashboard.svg" alt="LiteBox macOS Native SwiftUI Arayüzü" width="100%" />
</p>

---

## Neden LiteBox?

macOS'ta Docker Desktop arka planda sürekli çalışan bir Linux sanal makinesi (VM) açar ve boşta bile **2–6 GB RAM** tüketir. Günlük geliştirmede **PHP, MySQL, PostgreSQL, Redis, Mailpit ve phpMyAdmin** kullanıyorsan, Mac'inin belleğini ve pilini tüketen bir Linux VM'ine ihtiyacın yok.

**LiteBox**, hafif bir **Rust çekirdek motorunu** (`litebox` CLI) **Native SwiftUI macOS Uygulaması + Menü Çubuğu** ile birleştirerek Homebrew servislerini **her proje için SSD'de tamamen izole klasörlerde** (`~/.litebox/projects/<proje>`) çalıştırır — proje klasörlerinize **hiçbir ekstra dosya** (`litebox.toml`, `.litebox` vb.) bırakmaz:

| Ölçüm | Docker Desktop (macOS) | OrbStack | LiteBox (Native Rust + SwiftUI) |
|---|---|---|---|
| **Boşta RAM (kapalıyken)** | 2.000 – 4.000+ MB (VM) | 300 – 800 MB | **0 MB** |
| **PHP + MySQL aktif** | 3.000 – 6.000+ MB | 800 – 1.500 MB | **~150 – 220 MB** |
| **Başlatma süresi** | 15 – 40 sn (VM açılışı) | 2 – 4 sn | **< 1 saniye** |
| **Veri izolasyonu** | Sanal disk imajı (`.raw`) | Linux VM volume | **Proje bazlı SSD klasörleri** (`~/.litebox`) |
| **Arayüz RAM yükü** | Electron (~250 MB) | Native | **Native SwiftUI (~20 MB)** |

---

## Docker / OrbStack → LiteBox Geçiş Kurgusu

Port çakışması, bozulan `.env` adresleri veya manuel SQL aktarımları yaşamadan mevcut ortamınızdan tek tıkla geçin:

<p align="center">
  <img src="assets/migration-architecture.svg" alt="Docker ve OrbStack'tan LiteBox'a 4 Adımlı Geçiş Kurgusu" width="100%" />
</p>

<p align="center">
  <img src="assets/ui-migration-wizard.svg" alt="LiteBox Canlı Docker ve OrbStack Aktarım Sihirbazı" width="100%" />
</p>

- **Port Koruma & Çakışma Önleme:** `nginx + php-fpm` konteynerlerini tek projede doğru eşler, port `80` dahil mevcut host portlarını korur ve yalnızca gerçek çakışma varsa otomatik boş port atar.
- **Port Boşalma Beklemesi:** Docker / OrbStack kapatıldıktan sonra LiteBox servisleri başlatmadan önce tüm TCP portlarının `127.0.0.1` üzerinde gerçekten serbest kalmasını bekler.
- **Otomatik `.env` Uyarlama & Kullanıcı Senkronizasyonu:** `DB_HOST=mysql`, `REDIS_HOST=redis`, `MAIL_HOST=mailpit` gibi Docker DNS adlarını `127.0.0.1` ve taşınan portlara günceller (orijinal yedeği `~/.litebox/projects/<id>/env.docker.bak` altında saklar) ve Docker'daki `MYSQL_USER` / `MYSQL_PASSWORD` bilgilerini LiteBox MySQL'ine otomatik tanımlar.
- **Temiz Proje Dizini:** Proje klasörlerinize `litebox.toml` veya yedek dosyası yazmaz; git çalışma alanınız tertemiz kalır.

---

## Özellikler

- **Modern Flat SwiftUI Arayüzü & Menü Çubuğu:** Genel Bakış panosu, kenar çubuğu proje arama ve hızlı Başlat/Durdur butonları, canlı Swift Charts bellek grafiği ve sekmeli proje detay ekranı.
- **Optimize Rust Çekirdeği (`litebox`):** Tek geçişli `/bin/ps` süreç telemetrisi, önbellekli SSD boyut ölçümü, anlık port çakışma kontrolü ve güvenli `SIGTERM` kapatma.
- **4 İş Parçacıklı PHP & PECL Eklentileri:** `PHP_CLI_SERVER_WORKERS=4` ile eşzamanlı istek desteği, Nginx uyumlu `router.php` ve Homebrew `php.ini` + PECL (`redis`, `imagick`) uyumluluğu.
- **Tek Tıkla SQL Yedekleme & Port Düzeltme:** MySQL/PostgreSQL için `.sql` dışa/içe aktarma (`db-dump` / `db-import`) ve çakışan portları otomatik çözme (`fix-ports`).
- **Canlı Log Arama & Otomatik Yenileme:** Servis loglarında anlık arama, canlı takip anahtarı ve tek tıkla kopyalama.

---

## Hızlı Kurulum

### Homebrew ile Kurulum (Önerilen)

```bash
brew install --cask andacbasaran/tap/litebox
```

Bu tek komut hem **`LiteBox.app`** uygulamasını (`/Applications`) hem de terminaldeki **`litebox`** CLI aracını Gatekeeper uyarısı olmadan kurar.

### CLI Kullanımı

```bash
# Çalışan Docker / OrbStack konteynerlerini tara ve aktar
litebox scan-docker
litebox migrate-docker --migrate-db true --update-env true --stop-vm true --start-after true

# Veya mevcut bir docker-compose.yml projesini içe aktar
litebox import-compose ~/Projects/uygulamam

# Başlat, izle, veritabanı yedekle ve durdur
litebox up uygulamam
litebox status
litebox db-dump uygulamam --out yedek.sql
litebox db-import uygulamam --file yedek.sql
litebox fix-ports uygulamam
litebox down uygulamam
```

### Kaynaktan Derleme

```bash
git clone https://github.com/Andacbasaran/LiteBox.git
cd LiteBox
chmod +x scripts/build-app.sh
./scripts/build-app.sh
open dist/LiteBox.app
```

---

## Lisans

MIT © 2026 [Andaç Başaran](https://github.com/Andacbasaran)
