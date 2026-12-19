"""Reúne los avisos de las dependencias realmente instaladas para cada plataforma."""
import argparse
import hashlib
import json
import re
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "out"
BUNDLE = ROOT / "dist"


def notices(base, explicit=None):
    """Incluye ficheros auxiliares de proveedores y fuentes cuando están distribuidos."""
    names = {p for p in base.iterdir() if re.match(
        r"^(?:LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT)(?:[.\-_ ].*)?$", p.name, re.I)}
    if explicit:
        names.add(base / explicit)
    for folder in ("licenses", "LICENSES", "vendor", "fonts", "src/fonts", "third_party"):
        sub = base / folder
        if sub.is_dir():
            names.update(p for p in sub.rglob("*") if re.match(
                r"^(?:LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT|OFL|UFL|APACHE|MIT|ZLIB)(?:[._\- ].*)?$", p.name, re.I))
    result = []
    for path in sorted(names):
        if path.is_file() and path.stat().st_size < 800000:
            data = path.read_text(encoding="utf-8-sig", errors="replace").strip()
            if data and "\x00" not in data:
                result.append([path.relative_to(base).as_posix(), data])
    header = base / "vendor/src/meshoptimizer.h"
    if header.is_file():
        footer = header.read_text(encoding="utf-8").rsplit("/**", 1)[-1].split("*/", 1)[0]
        if "Permission is hereby granted" in footer:
            result.append(["vendor/src/meshoptimizer.h", footer.strip()])
    return result


def gather(metadata):
    graph = json.loads(metadata.read_text(encoding="utf-8-sig"))
    resolved = {node["id"] for node in graph["resolve"]["nodes"]}
    return {f"{p['name']} {p['version']}": {
        "license": p["license"] or "ver aviso adjunto",
        "url": p["repository"] or f"https://crates.io/crates/{p['name']}/{p['version']}",
        "notices": notices(Path(p["manifest_path"]).parent, p["license_file"]),
    } for p in graph["packages"] if p["id"] in resolved and p["source"]}


def web():
    base = ROOT / "web"
    result = {}
    for name in json.loads((base / "package.json").read_text())["dependencies"]:
        module = base / "node_modules" / name
        package = json.loads((module / "package.json").read_text(encoding="utf-8"))
        result[f"{name} {package['version']} (npm)"] = {
            "license": package["license"],
            "url": "https://www.npmjs.com/package/" + name,
            "notices": notices(module),
        }
    return result


def emit(tags):
    entries = web()
    for tag in tags:
        entries.update(json.loads((OUT / f"notices.{tag}.json").read_text(encoding="utf-8")))
    # Algunos crates de un mismo repositorio solo llevan el identificador
    # SPDX. Se adjunta la copia del texto común de la propia distribución.
    all_files = [s for item in entries.values() for _, s in item["notices"]]
    required = [
        ("Apache-2.0", "apache license", "version 2.0, january 2004"),
        ("BSL-1.0", "boost software license", "version 1.0"),
        ("CC0-1.0", "cc0 1.0", "waiver"),
    ]
    for package, record in entries.items():
        if package.startswith(("peg-runtime ", "peg-macros ")):
            record["notices"] = entries["peg " + package.split()[1]]["notices"]
        if not record["notices"] or package.startswith(("meshopt ", "epaint_default_fonts ")):
            for spdx, title, version in required:
                if spdx in record["license"]:
                    standard = next((s for s in all_files if title in s.lower() and version in s.lower()), None)
                    if standard:
                        record["notices"].append([spdx, standard])
                    break
    out = ["Molde · Dependencias y avisos de terceros",
           "Se incluyen también dependencias de compilación y opcionales. Los avisos",
           "idénticos se reproducen una vez y se identifican con el mismo código.", ""]
    common = defaultdict(list)
    texts = {}
    missing = []
    for name, pkg in sorted(entries.items(), key=lambda item: item[0].lower()):
        out.append(f"{name}  ·  {pkg['license']}")
        out.append(pkg["url"])
        if not pkg["notices"]:
            if pkg["license"]=="CC0-1.0":
                out.append("  https://creativecommons.org/publicdomain/zero/1.0/legalcode")
            else:
                missing.append(name)
        for path, data in pkg["notices"]:
            key = hashlib.sha256(data.encode("utf-8")).hexdigest()[:16]
            texts[key] = data
            common[key].append(name)
            out.append(f"  [{key}] {path}")
        out.append("")
    for key, data in texts.items():
        out.extend(["=" * 72, f"[{key}] " + ", ".join(sorted(set(common[key]))), "", data, ""])
    BUNDLE.mkdir(exist_ok=True)
    (BUNDLE / "LICENCIAS.txt").write_text("\n".join(out), encoding="utf-8")
    print(f"{len(entries)} paquetes, {len(texts)} avisos. Sin fichero separado", missing)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--collect", metavar="PLATAFORMA")
    parser.add_argument("--combine", nargs="+", metavar="PLATAFORMA")
    args = parser.parse_args()
    if args.collect:
        packages = gather(OUT / f"metadata.{args.collect}.json")
        (OUT / f"notices.{args.collect}.json").write_text(
            json.dumps(packages, ensure_ascii=False), encoding="utf-8")
        print(args.collect, len(packages))
    if args.combine:
        emit(args.combine)


if __name__ == "__main__":
    main()
