# LiteBox

**macOS için VM'siz, ultra düşük RAM tüketimli, Native (SwiftUI + Rust) Docker alternatifi.**

[English Documentation](README.md) · [Tanıtım Sitesi](https://litebox.andacbasaran.com/) · [macOS İndir (.dmg)](https://github.com/Andacbasaran/LiteBox/releases/latest) · [Değişiklik Günlüğü](CHANGELOG.md)

---

## Neden LiteBox?

macOS'ta Docker Desktop arka planda sürekli çalışan bir Linux sanal makinesi (VM) açar ve boşta bile **2–6 GB RAM** tüketir. Günlük geliştirmede **PHP, MySQL ve Redis** kullanıyorsan, Mac'inin belleğini ve pilini tüketen bir Linux VM'ine ihtiyacın yok.

**LiteBox**, hafif bir **Rust çekirdek motorunu** (`litebox` CLI) **Native SwiftUI macOS Uygulaması + Menu Bar** ile birleştirerek Homebrew servislerini **her proje için SSD'de tamamen izole klasörlerde** (`~/.litebox/projects/<proje>`) ve düşük RAM limitleriyle çalıştırır:

| Ölçüm | Docker Desktop (macOS) | LiteBox (Native Rust + SwiftUI) |
|---|---|---|
| **Boşta RAM (kapalıyken)** | 2.000 – 4.000+ MB (VM) | **0 MB** |
| **PHP + MySQL aktif** | 3.000 – 6.000+ MB | **~150 – 220 MB** |
| **Başlatma süresi** | 15 – 40 sn (VM açılışı) | **< 1 saniye** |
| **Veri izolasyonu** | Sanal disk imajı (`.raw`) | **Proje bazlı SSD klasörleri** (`~/.litebox`) |
| **Arayüz RAM yükü** | Electron (~250 MB) | **Native SwiftUI (~20 MB)** |

---

## Özellikler

- **Native macOS Uygulaması & Menu Bar:** Menü çubuğunda canlı RAM göstergesi, proje bazlı tek tıkla Başlat/Durdur, servis bazlı kontrol, bağlantı adresi kopyalama ve canlı log görüntüleyici.
- **Rust Çekirdek Motoru (`litebox`):** Arka planda daemon gerektirmez; canlı RSS RAM / CPU / SSD ölçümü ve temiz kapatma (`SIGTERM` ile MySQL/Redis verilerini SSD'ye güvenle yazar).
- **Proje Bazlı SSD İzolasyonu:** Her projenin kendi `my.cnf`, MySQL `datadir`, Redis `dump.rdb`, `php.ini`, `pids/` ve `logs/` klasörü vardır; projeler birbirine asla karışmaz.
- **Ultra Düşük RAM MySQL Profili:** `performance_schema=OFF`, `mysqlx=0` ve kısıtlı `innodb_buffer_pool_size` (32M / 64M / 128M) ayarlarını otomatik uygular.
- **Çoklu PHP Sürümü & Tek Tıkla Homebrew Kurulumu:** Yüklü `php` ve `php@8.x` sürümlerini otomatik tanır, eksik servisleri (örn. Redis) arayüzden tek tıkla kurar.

---

## Hızlı Kurulum

### Homebrew ile Kurulum (Önerilen)

```bash
brew install --cask --no-quarantine andacbasaran/tap/litebox
```

Bu tek komut hem **`LiteBox.app`** uygulamasını (`/Applications`) hem de terminaldeki **`litebox`** CLI aracını Gatekeeper uyarısı olmadan kurar.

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
