"""Lightweight JSON preferences store for MovieBox Desktop."""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any


class Prefs:
    """Thread-safe atomic JSON preferences stored under XDG_CONFIG_HOME."""

    def __init__(self, config_dir: Path) -> None:
        self.config_dir = config_dir
        self.path = config_dir / "desktop_prefs.json"
        self._data: dict[str, Any] = {}
        self.load()

    def load(self) -> None:
        try:
            if self.path.is_file():
                raw = json.loads(self.path.read_text(encoding="utf-8"))
                if isinstance(raw, dict):
                    self._data = raw
        except Exception:
            self._data = {}

    def save(self) -> None:
        try:
            self.config_dir.mkdir(parents=True, exist_ok=True)
            tmp = self.path.with_suffix(".json.tmp")
            tmp.write_text(json.dumps(self._data, indent=2, sort_keys=True), encoding="utf-8")
            os.replace(tmp, self.path)
        except Exception:
            pass

    def get(self, key: str, default: Any = None) -> Any:
        return self._data.get(key, default)

    def set(self, key: str, value: Any) -> None:
        if key in self._data and self._data[key] == value:
            return
        self._data[key] = value
        self.save()

    def set_many(self, updates: dict[str, Any]) -> None:
        changed = False
        for key, value in updates.items():
            if key not in self._data or self._data[key] != value:
                self._data[key] = value
                changed = True
        if changed:
            self.save()

    def remove(self, key: str) -> None:
        if key in self._data:
            del self._data[key]
            self.save()

    def contains(self, key: str) -> bool:
        return key in self._data
