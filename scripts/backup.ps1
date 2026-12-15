# Daily SQLite + uploads backup script for Windows (SRS SA-1 / IN-2)
param(
    [string]$DbPath = "data\mun.db",
    [string]$UploadDir = "uploads",
    [string]$BackupDir = "data\backups"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $BackupDir | Out-Null
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$zipPath = Join-Path $BackupDir "mun-backup-$stamp.zip"

Compress-Archive -Path $DbPath, $UploadDir -DestinationPath $zipPath -Force
Write-Output "Backup created: $zipPath"
