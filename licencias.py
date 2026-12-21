# Regenera la lista de crates y sus licencias en crates/app/assets/licencias.txt.
# Se queda con lo escrito a mano (fuentes, iconos, gramáticas) y rehace lo de enmedio con `cargo metadata`.
# Uso: py licencias.py   (con el cargo de ..\_rust en el PATH, como en compilar.ps1)
import json, os, subprocess, sys
from collections import defaultdict

RAIZ = os.path.dirname(os.path.abspath(__file__))
ARCHIVO = os.path.join(RAIZ, "crates", "app", "assets", "licencias.txt")
BARRA, RAYA = "=" * 78, "-" * 78
INICIO, FIN = "Crates de Rust incluidos", "Gramáticas y temas de colores del código"


def crates_del_exe(meta):
    """Paquetes que van dentro del exe: dependencias normales de `forja` en Windows (sin dev ni build)."""
    nodos = {n["id"]: n for n in meta["resolve"]["nodes"]}
    raiz = next(p["id"] for p in meta["packages"] if p["name"] == "forja")
    vistos, pila = set(), [raiz]
    while pila:
        for d in nodos[pila.pop()]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]) and d["pkg"] not in vistos:
                vistos.add(d["pkg"]); pila.append(d["pkg"])
    locales = {p["id"] for p in meta["packages"] if p["source"] is None}
    return [p for p in meta["packages"] if p["id"] in vistos and p["id"] not in locales]


def textos_licencia(p):
    """Cada archivo de licencia del paquete, por separado: así el texto de Apache sale una vez para todos."""
    carpeta = os.path.dirname(p["manifest_path"])
    nombres = sorted(n for n in os.listdir(carpeta)
                     if n.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"))
                     and os.path.isfile(os.path.join(carpeta, n)))
    textos = [open(os.path.join(carpeta, n), encoding="utf-8", errors="replace").read().strip() for n in nombres]
    return textos or [f"(Sin archivo de licencia en el paquete; licencia declarada: {p['license'] or '?'})"]


def seccion(paquetes):
    paquetes = sorted(paquetes, key=lambda p: (p["name"], p["version"]))
    lineas = [BARRA, f"{INICIO} ({len(paquetes)})", BARRA]
    lineas += [f"{p['name']} {p['version']} — {p['license'] or '?'}" for p in paquetes]
    grupos, texto = defaultdict(list), {}
    for p in paquetes:
        for t in textos_licencia(p):
            clave = " ".join(t.split())  # el mismo texto con otros espacios o saltos cuenta como igual
            texto.setdefault(clave, t)
            if f"{p['name']} {p['version']}" not in grupos[clave]:
                grupos[clave].append(f"{p['name']} {p['version']}")
    for clave, quien in sorted(grupos.items(), key=lambda g: g[1]):
        lineas += ["", RAYA, "Aplica a: " + ", ".join(quien), RAYA, texto[clave]]
    return "\n".join(lineas) + "\n\n"


def main():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
        cwd=RAIZ, capture_output=True, text=True, encoding="utf-8", check=True).stdout)
    viejo = open(ARCHIVO, encoding="utf-8").read()
    a = viejo.index(BARRA + "\n" + INICIO)
    b = viejo.index(BARRA + "\n" + FIN)
    nuevo = viejo[:a] + seccion(crates_del_exe(meta)) + viejo[b:]
    open(ARCHIVO, "w", encoding="utf-8", newline="\n").write(nuevo)
    print("crates:", nuevo[a:].split("\n")[1])


if __name__ == "__main__":
    sys.exit(main())
