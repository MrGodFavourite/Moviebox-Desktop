"""Off-thread backup and restore of add-ons, settings, favorites, and history."""

from __future__ import annotations

import shutil
import threading
from pathlib import Path

from .prefs import Prefs


class BackupManager:
    """Ports BackupManager.kt to ~/Documents/MovieBox-backup/."""

    BACKUP_FILES = [
        ("config", "addons_config.json"),
        ("config", "config.json"),
        ("config", "tv_config.json"),
        ("config", "addons_seeded.json"),
        ("config", "desktop_prefs.json"),
        ("data", "favorites.json"),
        ("data", "history.json"),
        ("data", "livetv_favorites.json"),
    ]

    def __init__(self, config_dir: Path, data_dir: Path, prefs: Prefs) -> None:
        self.config_dir = config_dir
        self.data_dir = data_dir
        self.prefs = prefs

    @staticmethod
    def backup_dir() -> Path:
        docs = Path.home() / "Documents"
        if not docs.exists():
            docs = Path.home()
        return docs / "MovieBox-backup"

    def _resolve_local(self, bucket: str, filename: str) -> Path:
        base = self.config_dir if bucket == "config" else self.data_dir
        return base / filename

    def restore_sync(self, force: bool = False) -> int:
        if not force and self.prefs.get("restore_checked", False):
            return 0
        restored = 0
        try:
            src = self.backup_dir()
            if src.is_dir():
                for bucket, filename in self.BACKUP_FILES:
                    f = src / filename
                    if f.is_file() and f.stat().st_size > 0:
                        dst = self._resolve_local(bucket, filename)
                        if force or not dst.is_file() or dst.stat().st_size == 0:
                            dst.parent.mkdir(parents=True, exist_ok=True)
                            shutil.copy2(f, dst)
                            restored += 1
        except Exception:
            pass
        self.prefs.set("restore_checked", True)
        if restored > 0:
            self.prefs.load()
        return restored

    def backup_sync(self) -> int:
        copied = 0
        try:
            dst = self.backup_dir()
            dst.mkdir(parents=True, exist_ok=True)
            for bucket, filename in self.BACKUP_FILES:
                f = self._resolve_local(bucket, filename)
                if f.is_file() and f.stat().st_size > 0:
                    shutil.copy2(f, dst / filename)
                    copied += 1
        except Exception:
            pass
        return copied

    def backup_async(self) -> None:
        threading.Thread(target=self.backup_sync, daemon=True, name="mb-backup").start()
