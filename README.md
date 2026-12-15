# MUN Delegate Management System (浙大模联代表管理系统)

A full-stack, database-backed **Model United Nations Delegate Management System** built with **Rust (Axum)** and **SQLite**, featuring a responsive mobile & desktop web UI with an extensible bilingual i18n architecture (`zh-CN` / `en-US`, ready for additional locales).

Implemented against the **浙大模联代表管理系统 需求文档 ver 0.2** specification.

---

## Key Features

### 1. Multi-Role Registration, Auth & Granular RBAC
- **Delegate Registration**: Regular delegates, internal student delegates (student ID photo upload, student ID, college, enrollment year), observers, and faculty advisors (work card upload, college, employee ID); live school autocomplete; 4-digit team join code; email verification & password reset.
- **Management & Academic Roles (SE-1)**:
  - `dais` (委员会主席团 — scoped to assigned committee)
  - `academic` (总学术团队)
  - `finance` (财务团队)
  - `delegate_control` (代表控制团队)
  - `super_team` (最高权限团队)
  - `admin` (管理员)
  - Every capability is stored as an individual permission that admins can customize per account.
- **Security & Reliability**:
  - Passwords hashed with **Argon2** (`SE-2`).
  - National ID card numbers masked for unauthorized staff roles (`5.4.7 SE-1`).
  - Unique DB constraints prevent duplicate ID cards (`IN-2`) and duplicate seats (`IN-1`), with transactional seat allocation (`RO-1`).
  - Immutable **Audit Log** (`SE-3`) recording actor, action, target, and timestamp.
  - 5 MB single-file upload guard (`PE-4`).

### 2. Academic Testing & Allocation
- **Round 1**: Download test prompt, submit before deadline, academic review notes, assign committee, email/SMS notifications, Excel `.xlsx` export.
- **Round 2 (per-committee configurable)**:
  - `written`: Download & upload Round 2 written prompt/response.
  - `interview`: Book up to **3 time slots in 15-minute increments**, Dais receives notification, confirms a slot, conducts interview, and assigns seat.
  - `none`: Direct seat allocation.
  - Selecting **Observer** seat automatically converts the delegate's role to `observer`.
  - Dedicated priority view surfacing delegates who submitted Round 2 tests or booked interviews.

### 3. Payments, Refunds & Special Services
- Itemized payment orders: Conference Fee (auto-priced by delegate type), Hotel Accommodation (per-night rate), and Special Services (auto-enrolls upon payment confirmation).
- Unique **Transaction Serial Number** generated from payment type, delegate/team number, timestamp, and delegate type, accompanied by Alipay QR/account, bank transfer, and cash-mail details.
- Automated **Refund Policy Engine**: 100% refund before full-refund cutoff, 50% refund before half-refund cutoff, blocked after cutoff; supports Alipay, Bank transfer, and On-site Cash (restricted to special services); dispatches Finance SMS alert.

### 4. Team / Delegation Leader Portal
- Team registration with public email, management password, and exclusive 4-digit join code.
- First-login mandatory Team Leader designation.
- Search and multi-select add/remove members (prompts & deletes team if all members removed), transfer leadership (dissolves team if no other members remain), edit team info (notifies Organizing Committee on name/email changes).
- Batch team payment orders, batch refunds, batch conference drop requests, and batch special-service exit requests.

### 5. Administration, Excel I/O, 253 SMS & Disaster Backup
- Conference setup: bilingual titles/overviews/guides, exact-to-the-minute deadlines, default fee schedule, Alipay QR upload, bank & cash info.
- Committees CRUD covering **Regular, Special, Linked Crisis (`crisis_linked`), and Main Press Center (`mpc`)** with **Excel/CSV delegation roster import** and automatic seat generation.
- Excel `.xlsx` export for active delegates, academic lists, and special service rosters; Excel/CSV batch staff account import.
- **253 SMS Gateway** integration (`SMS_253_ACCOUNT` / `SMS_253_PASSWORD`) with templates, committee scoping, scheduled reminders, and outbox logging.
- Standalone hidden **Force-Login** route (`/admin/force-login`) with impersonation banner & one-click return to admin session.
- One-click atomic SQLite backup download (`VACUUM INTO`) and daily backup scripts (`scripts/backup.sh`, `scripts/backup.ps1`).

---

## Quick Start (Local)

### Prerequisites
- Rust toolchain (`cargo` & `rustc`)

### Run Locally
```bash
cp .env.example .env
cargo run
```
Open **http://localhost:8080** in your browser (desktop or mobile).

### Seeded Demo Accounts (`SEED_DEMO_DATA=true`)
| Portal | Email | Password | Role |
|---|---|---|---|
| Management / Admin | `admin@zjumun.org` | `Admin123!` | Administrator (all permissions) |
| Management | `super@zjumun.org` | `Admin123!` | Super Team (includes Force-Login) |
| Management | `control@zjumun.org` | `Admin123!` | Delegate Control |
| Management | `finance@zjumun.org` | `Admin123!` | Finance Team |
| Management | `academic@zjumun.org` | `Admin123!` | General Academic Team |
| Management | `dais.unsc@zjumun.org` | `Admin123!` | UNSC Committee Dais |
| Delegate (Leader) | `lin.wei@zju.edu.cn` | `Delegate123!` | Internal Delegate & ZJU Team Leader |
| Delegate | `chen.yu@fudan.edu.cn` | `Delegate123!` | Regular Delegate (UNSC Round 2 Interview) |
| Team | `team.zju@zjumun.org` | `Delegate123!` | Zhejiang University Delegation (Join Code `8826`) |

---

## Deploying to an Online Web Server

### Option 1: Docker Compose (Recommended)
```bash
docker compose up -d --build
```
To enable HTTPS (TLS 1.2/1.3) via Nginx:
1. Place your TLS certificate and private key in `deploy/certs/fullchain.pem` and `deploy/certs/privkey.pem`.
2. Uncomment the `nginx` service block in `docker-compose.yml`.
3. Run `docker compose up -d`.

### Option 2: Cloud Platforms (Fly.io, Render, Railway, VPS)
The included `Dockerfile` builds a compact, self-contained Linux binary serving on `0.0.0.0:8080` with persistent volumes at `/app/data` (SQLite database) and `/app/uploads` (uploaded files).

---

## Extending Internationalization (i18n)

UI translations live under `static/locales/`:
1. Copy `static/locales/en-US.json` to `static/locales/<your-locale>.json` (for example `ja-JP.json` or `fr-FR.json`) and translate the strings.
2. Add an entry `{ "code": "ja-JP", "label": "日本語", "dir": "ltr" }` to `static/locales/manifest.json`.
3. The language selector in the navigation bar automatically discovers and loads the new locale with zero code changes.

---

## Running Tests

```bash
cargo test
```
