# LiteBox

**macOS için sanal makinesiz (Zero-VM), ultra düşük RAM tüketimli, Native (SwiftUI + Rust) Docker & OrbStack alternatifi.**

[English Documentation](README.md) · [Tanıtım Sitesi](https://litebox.andacbasaran.com/) · [GitHub Sürümleri](https://github.com/Andacbasaran/LiteBox/releases/latest) · [Değişiklik Günlüğü](CHANGELOG.md)

<p align="center">
  <img src="assets/ui-dashboard.svg" alt="LiteBox macOS Native SwiftUI Arayüzü" width="100%" />
</p>

---

## Neden LiteBox?

macOS'ta Docker Desktop arka planda sürekli çalışan bir Linux sanal makinesi (VM) açar ve boşta bile **2–6 GB RAM** tüketir. Günlük geliştirmede **PHP, MySQL, PostgreSQL, Redis, Mailpit ve phpMyAdmin** kullanıyorsan, Mac'inin belleğini ve pilini tüketen bir Linux VM'ine ihtiyacın yok.

**LiteBox**, hafif bir **Rust çekirdek motorunu** (`litebox` CLI) **Native SwiftUI macOS Uygulaması + Menü Çubuğu** ile birleştirerek Homebrew servislerini **her proje için SSD'de tamamen izole klasörlerde** (`~/.litebox/projects/<proje>`) çalıştırır — proje klasörlerinize **hiçbir ekstra dosya** (`litebox.toml`, `.litebox` vb.) bırakmaz:

| Ölçüm (Apple Silicon M-serisi, macOS 14/15) | Docker Desktop (macOS) | OrbStack | LiteBox (Native Rust + SwiftUI) |
|---|---|---|---|
| **Boşta RAM (tüm projeler kapalı)** | 2.000 – 4.000+ MB (Linux VM) | 300 – 800 MB | **0 MB** |
| **Aktif RAM (PHP + MySQL 8 + Redis)** | 3.000 – 6.000+ MB | 800 – 1.500 MB | **~150 – 220 MB** |
| **Soğuk başlatma (kapalıdan)** | 15 – 40 sn (VM açılışı) | 2 – 4 sn | **< 1 saniye** |
| **Sıcak yeniden başlatma** | 4 – 10 sn | 1.5 – 3 sn | **~0.4 saniye** |
| **Dosya I/O (Laravel/Composer bind mount)** | Yavaş (VirtioFS / FUSE yükü) | Hızlı (özel FS) | **Native APFS (%0 ek yük)** |
| **PHP Eşzamanlılık & Önbellek** | Konteynere bağlı | Konteynere bağlı | **8-Worker PHP + OPcache CLI** |
| **Yerel `.test` HTTP & HTTPS (TLS)** | Manuel Traefik/Nginx + sertifika | Yerleşik | **Yerleşik Port 80 + Port 443 (`rustls` + `mkcert`/CA)** |
| **Veri izolasyonu** | Sanal disk imajı (`.raw`) | Linux VM volume | **Proje bazlı SSD klasörleri** (`~/.litebox`) |
| **Uygulama boyutu & Arayüz RAM** | ~600 MB (Electron ~250 MB RAM) | ~180 MB (Native) | **~3 MB (Native SwiftUI ~20 MB RAM)** |

---

## LiteBox vs. Tam Docker: Neler Yapılabilir, Neler Yapılamaz?

LiteBox bir Linux sanal makinesi veya OCI konteyner motoru **değildir**; web ve veritabanı geliştirme yığınları için özel tasarlanmış native bir macOS motorudur. Ne zaman Docker'ın yerini tamamen alabileceğini, ne zaman tam Docker/OrbStack gerektiğini şeffaf şekilde özetledik:

### ✅ LiteBox ile Neler Yapılabilir? (Sıfır VM)
- **Web & Veritabanı Yığınları:** **PHP (8.1–8.4)**, **MySQL (8.0 / 8.4 / 9.x / MariaDB)**, **PostgreSQL (14–17)**, **Redis**, **Mailpit** ve **phpMyAdmin** servislerini Homebrew üzerinden proje bazlı veri ve port izolasyonuyla native çalıştırma.
- **Arka Plan İşçileri (Workers):** Vite (`npm run dev`), Laravel `queue:work`, Horizon veya zamanlayıcıları canlı RAM ölçümü ve ayrı loglarla proje içinde çalıştırma.
- **Özel Alan Adları & Yerel HTTPS:** Port 80 ve Port 443 (`https://projem.test`) üzerinden `rustls` + `mkcert` (veya otomatik yerel OpenSSL CA) ile sıfır konfigürasyon yerel HTTPS.
- **Docker & Compose CLI Uyumluluğu (`docker-compat`):** `~/.litebox/bin/docker` ve `docker-compose` yönlendirmesiyle `compose up/down/start/stop/restart/ps/logs/exec/run/config/rm` ve `docker ps/run/start/stop/restart/logs/exec/cp/stats/top/port/inspect/rm/rmi/images/volume/network/system df|prune` komutlarını sıfır VM ile çalıştırma (Cursor, Claude Code, Antigravity gibi AI ajanları için ideal).
- **Tek Tıkla SQL Yedek/Geri Yükleme & Göç:** `.sql` / `.sql.gz` streaming yedekleme (çift DB projelerde `--engine mysql|postgres` seçimiyle) ve çalışan Docker/OrbStack konteynerlerinden 1 tıkla geçiş.

### ❌ LiteBox ile Neler Yapılamaz? (Tam Docker / OrbStack / Colima Gerektirir)
- **Özel `Dockerfile` Derleme & İmaj Yayınlama:** `docker build`, `docker push`, çok aşamalı Linux imaj üretimi ve container registry (Docker Hub / GHCR) iş akışları.
- **Rastgele Linux Konteynerleri & Desteklenmeyen Servisler:** LiteBox'ın native yönetmediği konteyner servisleri (ör. Kafka, Elasticsearch, MongoDB, RabbitMQ, konteyner içi Go/Rust/Python Linux ikilileri, GPU/CUDA iş yükleri).
- **Linux Çekirdek İzolasyonu & Emülasyon:** Linux namespace/cgroups izolasyonu, `iptables`/overlay ağları veya Rosetta/QEMU ile `linux/amd64` Linux emülasyonu.
- **Orkestrasyon & Distro Birebirliği:** Kubernetes (`kind`, `k3d`, `minikube`), Docker Swarm veya belirli bir Linux dağıtımının (`Alpine`/`Debian` `musl`/`glibc`) üretim birebirliği testleri.

> **Özet kural:** Günlük işin **PHP / Laravel / CodeIgniter / WordPress / Symfony + MySQL / PostgreSQL / Redis + Node/Vite** ise LiteBox, Docker Desktop'ın yaklaşık %5 RAM'iyle tam yerini tutar. Linux imajı derleyip yayınlıyor veya özel Linux mikroservisleri çalıştırıyorsan LiteBox'ın yanında OrbStack veya Colima tutabilirsin.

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

- **Modern Flat SwiftUI Arayüzü & Menü Çubuğu (TR / EN):** Genel Bakış panosu, kenar çubuğu proje arama ve hızlı Başlat/Durdur butonları, canlı Swift Charts bellek grafiği, İngilizce/Türkçe canlı dil seçimi ve isteğe bağlı Menü Çubuğu simgesi.
- **Optimize Rust Çekirdeği (`litebox`):** Tek geçişli `/bin/ps` süreç telemetrisi, önbellekli SSD boyut ölçümü, anlık port çakışma kontrolü, `kqueue` anlık log izleyici ve güvenli `SIGTERM` kapatma.
- **8 İş Parçacıklı PHP + OPcache & PECL Eklentileri:** `PHP_CLI_SERVER_WORKERS=8` ve `opcache.enable_cli=1` ile yüksek hız, Nginx uyumlu `router.php` ve Homebrew `php.ini` + PECL (`redis`, `imagick`, `xdebug`) uyumluluğu.
- **Yerel HTTPS / TLS (`.test` için Port 443):** `rustls` tabanlı SNI/Host yönlendirmeli Port 443 reverse proxy (`litebox tls install`), `mkcert` veya otomatik yerel OpenSSL CA desteği.
- **Tek Tıkla SQL Yedekleme & Port Düzeltme:** MySQL/PostgreSQL için streaming `.sql` / `.sql.gz` dışa/içe aktarma (`db-dump --engine mysql|postgres`) ve çakışan portları otomatik çözme (`fix-ports`).
- **Güvenli Varsayılan Ağ:** Servisler varsayılan olarak yalnızca `127.0.0.1` üzerinde dinler (ortak Wi-Fi'da güvenli); isteğe bağlı LAN (`0.0.0.0`) erişimi Ayarlar'dan açılabilir.

---

## Hızlı Kurulum

### Homebrew ile Kurulum (Önerilen)

```bash
brew install --cask andacbasaran/tap/litebox
```

Bu tek komut hem **`LiteBox.app`** uygulamasını (`/Applications`) hem de terminaldeki **`litebox`** CLI aracını kurar.

> **macOS Gatekeeper Notu:** LiteBox açık kaynaklı ve ad-hoc imzalı bir uygulamadır. İlk açılışta macOS Gatekeeper uyarısı çıkarsa şu komutu çalıştırın:
> ```bash
> xattr -dr com.apple.quarantine /Applications/LiteBox.app
> ```

### CLI Kullanımı

```bash
# Çalışan Docker / OrbStack konteynerlerini tara ve aktar
litebox scan-docker
litebox migrate-docker --migrate-db true --update-env true --stop-vm true --start-after true

# Veya mevcut bir docker-compose.yml projesini içe aktar
litebox import-compose ~/Projects/uygulamam

# Başlat, izle, veritabanı yedekle, snapshot al, paylaş ve durdur
litebox up uygulamam
litebox status
litebox snapshot create uygulamam --label before-migration
litebox share start uygulamam
litebox dns install       # Şifresiz wildcard *.test DNS (/etc/resolver/test)
litebox mcp               # Cursor / Claude Code / Antigravity için yerel MCP sunucusu
eval "$(litebox shell-init)" # Proje bazlı otomatik CLI PHP sürüm geçişi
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
