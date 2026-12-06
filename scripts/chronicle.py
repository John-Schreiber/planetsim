#!/usr/bin/env python3
"""Write a natural history of a planetsim world with a language model.

An offline batch job (DESIGN.md, "Planned: scientific names, milestones and
an interactive tree", part 7): it never runs inside the game. Export a world
first:

    cargo run --release -p sim-lore --example chronicle -- 5 1 300

then write the chronicle, one chapter per era:

    python scripts/chronicle.py out/chronicle-1-300.json
    python scripts/chronicle.py out/chronicle-1-300.json --dry-run   # prompts only

The model is any OpenAI-compatible chat endpoint, such as a local
llama.cpp server (`llama-server -m model.gguf`), Ollama or LM Studio:

    CHRONICLE_URL    default http://localhost:8080/v1/chat/completions
    CHRONICLE_MODEL  default "local"
    CHRONICLE_API_KEY  optional bearer token

Only the standard library is used. The result is written next to the input
as Markdown (`.md`).
"""

import argparse
import json
import os
import sys
import urllib.request

SYSTEM = """You are a naturalist of the early nineteenth century writing a \
natural history of a newly discovered world, in measured, vivid English prose. \
Use the Latin names exactly as given, in italics (*Genus species*). Say what \
the record shows and nothing it does not: do not invent species, events, \
places or dates. Explain a name's meaning when it helps the reader. Times are \
millions of years (Myr) since the world's life began."""


def chapters(data):
    """Yield (title, facts) per era, oldest first."""
    eras = data["eras"]
    for i, era in enumerate(eras):
        start = era["start_myr"]
        end = era["end_myr"] if era["end_myr"] is not None else data["world"]["time_myr"]
        last = i == len(eras) - 1
        inside = lambda t: start <= t < end or (last and t <= end)
        facts = {
            "era": era,
            "milestones": [m for m in data["milestones"] if inside(m["time_myr"])],
            # Kept short so a small local model's context holds a chapter.
            "events": [e for e in data["events"] if inside(e["time_myr"])][:80],
            "classes_founded": [t for t in data["taxa"] if t["rank"] == "class" and inside(t["founded_myr"])],
            "orders_founded": [t for t in data["taxa"] if t["rank"] == "order" and inside(t["founded_myr"])][:25],
        }
        if last:
            facts["living_lineages"] = data["lineages"]
            facts["world_now"] = data["world"]
        title = era["name"] + (" (the present age)" if era.get("provisional") else "")
        yield title, facts


def prompt(title, facts, chapter, total):
    return (
        f"Chapter {chapter} of {total}: the {title}.\n"
        "Write 3 to 6 paragraphs on this era from the record below. Open with what "
        "the era's name means, follow the milestones and events in order, and close "
        + ("with the living world as it stands now, drawing on the field-guide entries."
           if "living_lineages" in facts else "with how the era ended.")
        + "\n\nRecord (JSON):\n" + json.dumps(facts, ensure_ascii=False, separators=(",", ":"))
    )


def ask(text):
    url = os.environ.get("CHRONICLE_URL", "http://localhost:8080/v1/chat/completions")
    body = {
        "model": os.environ.get("CHRONICLE_MODEL", "local"),
        "messages": [{"role": "system", "content": SYSTEM}, {"role": "user", "content": text}],
        "temperature": 0.7,
    }
    headers = {"Content-Type": "application/json"}
    if os.environ.get("CHRONICLE_API_KEY"):
        headers["Authorization"] = "Bearer " + os.environ["CHRONICLE_API_KEY"]
    req = urllib.request.Request(url, json.dumps(body).encode(), headers)
    with urllib.request.urlopen(req, timeout=3600) as r:
        return json.load(r)["choices"][0]["message"]["content"].strip()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("export", help="JSON from the chronicle example")
    ap.add_argument("--dry-run", action="store_true", help="print the prompts, call no model")
    args = ap.parse_args()
    with open(args.export, encoding="utf-8") as f:
        data = json.load(f)
    parts = list(chapters(data))
    w = data["world"]
    out = [f"# A Natural History of World {w['seed']}\n",
           f"*{w['time_myr']:.0f} million years of life; {w['lineages_ever']} lineages recorded.*\n"]
    for i, (title, facts) in enumerate(parts, 1):
        text = prompt(title, facts, i, len(parts))
        if args.dry_run:
            print(f"--- chapter {i}: {title} ({len(text)} chars)\n{text[:1500]}\n")
            continue
        print(f"chapter {i}/{len(parts)}: {title}", file=sys.stderr)
        out.append(f"\n## {i}. The {title}\n\n{ask(text)}\n")
    if not args.dry_run:
        path = os.path.splitext(args.export)[0] + ".md"
        with open(path, "w", encoding="utf-8") as f:
            f.write("\n".join(out))
        print(path)


if __name__ == "__main__":
    main()
