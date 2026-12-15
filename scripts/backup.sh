#!/usr/bin/env bash
# Daily SQLite + uploads backup script (SRS SA-1 / IN-2)
set -euo pipefail

DB_PATH="${DATABASE_PATH:-data/mun.db}"
UPLOAD_DIR="${UPLOAD_DIR:-uploads}"
BACKUP_DIR="${BACKUP_DIR:-data/backups}"
STAMP="$(date +%Y%m%d-%H%M%S)"

mkdir -p "$BACKUP_DIR"

sqlite3 "$DB_PATH" "VACUUM INTO '${BACKUP_DIR}/mun-${STAMP}.db';"
tar -czf "${BACKUP_DIR}/mun-bundle-${STAMP}.tar.gz" \
  -C "$BACKUP_DIR" "mun-${STAMP}.db" \
  -C "$(dirname "$UPLOAD_DIR")" "$(basename "$UPLOAD_DIR")"
rm -f "${BACKUP_DIR}/mun-${STAMP}.db"

echo "Backup created: ${BACKUP_DIR}/mun-bundle-${STAMP}.tar.gz"

# Optional off-site sync example (uncomment & configure rclone/aws/scp):
# rclone copy "${BACKUP_DIR}/mun-bundle-${STAMP}.tar.gz" remote:mun-backups/
