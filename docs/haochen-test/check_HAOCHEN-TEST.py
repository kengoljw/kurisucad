#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""HAOCHEN-TEST 判据：核对原始 verify JSON、渲染 PNG 与记录正文一致。

退出码：0 = 过；1 = 破；2 = 未查（文件缺失）。
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

BASE = Path(__file__).resolve().parent
VERIFY = BASE / "verify-20261224.json"
RECORD = BASE / "record.md"
RENDERS = BASE / "renders"
EXPECT_TOTAL = 4
FIELDS = ("entities", "serialized", "skipped", "texts", "layers", "sheets")


def main() -> int:
    missing = [p.name for p in (VERIFY, RECORD) if not p.is_file()]
    if not RENDERS.is_dir():
        missing.append("renders/")
    if missing:
        print("未查：缺少 " + "、".join(missing))
        return 2

    try:
        data = json.loads(VERIFY.read_text(encoding="utf-8"))
        text = RECORD.read_text(encoding="utf-8")
    except (OSError, json.JSONDecodeError) as exc:
        print(f"未查：读取失败 {exc}")
        return 2

    errors: list[str] = []
    if "topic: HAOCHEN-TEST" not in "\n".join(text.splitlines()[:15]):
        errors.append("record.md 前 15 行缺少 topic: HAOCHEN-TEST")
    if data.get("total") != EXPECT_TOTAL:
        errors.append(f"total={data.get('total')} != {EXPECT_TOTAL}")
    if data.get("ok") != EXPECT_TOTAL:
        errors.append(f"ok={data.get('ok')} != {EXPECT_TOTAL}")
    if data.get("failed") != 0:
        errors.append(f"failed={data.get('failed')} != 0")

    results = data.get("results", [])
    if len(results) != EXPECT_TOTAL:
        errors.append(f"results 数量={len(results)} != {EXPECT_TOTAL}")

    names = []
    for row in results:
        src = row.get("file", "")
        name = Path(src).name
        names.append(name)
        if row.get("status") != "ok":
            errors.append(f"{name}: status={row.get('status')}")
        serialized = row.get("serialized", 0)
        skipped = row.get("skipped", 0)
        entities = row.get("entities", 0)
        if serialized <= 0:
            errors.append(f"{name}: serialized={serialized} 非正数")
        if serialized + skipped != entities:
            errors.append(f"{name}: serialized+skipped != entities")
        if row.get("proxy_entities", 0) != 0 or row.get("proxy_rendered", 0) != 0:
            errors.append(f"{name}: 代理统计与快照不一致")
        if name not in text:
            errors.append(f"{name}: record.md 未列出该样本")
        for field in FIELDS:
            if str(row.get(field)) not in text:
                errors.append(f"{name}: record.md 未写出 {field}={row.get(field)}")
        png = RENDERS / (Path(name).stem + ".png")
        if not png.is_file():
            errors.append(f"{name}: 缺少渲染图 {png.name}")
        elif png.stat().st_size < 50000:
            errors.append(f"{name}: 渲染图过小 {png.stat().st_size}")

    for png in RENDERS.glob("*.png"):
        if png.stem not in {Path(n).stem for n in names}:
            errors.append(f"renders/{png.name}: 无对应样本")

    if errors:
        print("破：")
        for err in errors:
            print("  - " + err)
        return 1
    print(f"过：{EXPECT_TOTAL}/{EXPECT_TOTAL} 样本 ok，serialized+skipped=entities，记录与渲染证据一致")
    return 0


if __name__ == "__main__":
    sys.exit(main())
