"""Refresh the public reflector and BrandMeister catalogs bundled with CallSlot."""

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from hashlib import blake2s
from ipaddress import ip_address
from pathlib import Path
import csv
import json
import re
from urllib.request import urlopen


DROIDSTAR = "https://www.dudetronics.com/ar-dns/"
FCS = "https://raw.githubusercontent.com/g4klx/YSFClients/master/YSFGateway/FCSRooms.txt"
BRANDMEISTER = "https://api.brandmeister.network/v2/"
OUTPUT = Path(__file__).resolve().parents[1] / "air" / "radio_catalog.tsv"
HOST = re.compile(r"[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)+")


def download(url):
    with urlopen(url, timeout=20) as response:
        return response.read().decode("utf-8-sig", errors="replace")


def rows(source):
    return (line.strip() for line in source.splitlines()
            if line.strip() and not line.lstrip().startswith("#"))


def clean(value):
    return " ".join(value.split())[:120]


def public_host(host):
    try:
        address = ip_address(host)
        return address.version == 4 and address.is_global and not address.is_multicast
    except ValueError:
        return bool(HOST.fullmatch(host)) and not host.endswith((".local", ".localhost", ".internal"))


def main():
    sources = {
        "ysf": DROIDSTAR + "YSFHosts.txt", "fcs": FCS,
        "p25": DROIDSTAR + "P25Hosts.txt", "nxdn": DROIDSTAR + "NXDNHosts.txt",
        "ref": DROIDSTAR + "dplus.txt", "xrf": DROIDSTAR + "dextra.txt",
        "dcs": DROIDSTAR + "dcs.txt", "m17": DROIDSTAR + "M17Hosts-full.csv",
        "master": BRANDMEISTER + "master", "tg": BRANDMEISTER + "talkgroup",
    }
    with ThreadPoolExecutor() as pool:
        data = dict(zip(sources, pool.map(download, sources.values())))
    entries = {}

    def add(kind, key, name, host, port, target=""):
        host = host.lower().rstrip(".")
        if not str(port).isdigit() or not 1024 <= int(port) <= 65535 or not public_host(host):
            return
        entries.setdefault((kind, key), (clean(name), host, int(port), target))

    for row in rows(data["ysf"]):
        fields = row.split(";")
        if len(fields) < 5:
            continue
        key, name, description, host, port = fields[:5]
        if not re.fullmatch(r"\d{5}", key) or key in {"74306", "00052"}:
            continue
        add("ysf", key, f"{name} · YSF {key} · {description}".rstrip(" ·"), host, port)
        add("ysfvw", key, f"{name} · YSF {key} VW · {description}".rstrip(" ·"), host, port)

    for row in rows(data["fcs"]):
        key, _, name = row.partition(";")
        name = name.split(";")[0].strip()
        if (not re.fullmatch(r"FCS00[1-5]\d{2}", key) or key == "FCS00299"
                or not name or name.lower() in {"nn", "nouse", "echo", "parrot"}):
            continue
        for kind, suffix in (("fcs", ""), ("fcsvw", " VW")):
            add(kind, key, f"{key} · {name}{suffix}", key[:6].lower() + ".xreflector.net", 62500, key)

    for kind, port in (("ref", 20001), ("xrf", 30001), ("dcs", 30051)):
        for row in rows(data[kind]):
            parts = row.split()
            if len(parts) >= 2 and re.fullmatch(kind.upper() + r"\d{3}", parts[0]):
                key, host = parts[:2]
                if key != kind.upper() + "478":
                    add(kind, key, key, host, port, key)

    for kind, limit in (("p25", 0xffffff), ("nxdn", 65535)):
        for row in rows(data[kind]):
            parts = row.split()
            if len(parts) < 3:
                continue
            tg, host, port = parts[:3]
            if tg.isdigit() and 1 <= int(tg) <= limit and tg != "478":
                add(kind, tg, f"TG {tg} · {host}", host, port, tg)

    for fields in csv.reader(rows(data["m17"])):
        if len(fields) >= 7 and re.fullmatch(r"(?:M17|URF)-[A-Z0-9]{3}", fields[0]) and fields[0] != "M17-M17":
            key, _, ipv4, _, port, operator, country = fields[:7]
            add("m17", key, f"{key} · {country} · {operator}".rstrip(" ·"), ipv4, port, key)

    for master in json.loads(data["master"]):
        number = str(master["id"])
        if re.fullmatch(r"\d{4}", number) and number not in {"2222", "2081"}:
            # Open DMR Terminal: the login BrandMeister accepts from software clients without RF.
            add("odtp", number, f"BM {number} · {master['country']}",
                f"{number}.master.brandmeister.network", 54006, number)

    lines = []
    ids = set()
    counts = Counter()
    for (kind, key), (name, host, port, target) in sorted(entries.items()):
        digest = blake2s(f"{kind}/{key}".encode(), digest_size=4).digest()
        ident = int.from_bytes(digest, "big") | (1 << 31)
        if ident in ids:
            raise ValueError(f"Catalog ID collision at {kind}/{key}")
        ids.add(ident)
        counts[kind] += 1
        lines.append(f"{ident}\t{kind}\t{name}\t{host}\t{port}\t{target}")

    for number, label in sorted(json.loads(data["tg"]).items(), key=lambda item: int(item[0])):
        if 1 <= int(number) <= 0xffffff:
            lines.append(f"{number}\ttg\t{clean(label)}")
            counts["tg"] += 1

    if set(sources) - {"master"} - counts.keys() or counts["odtp"] < 10:
        raise ValueError(f"Incomplete catalog: {counts}")
    OUTPUT.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(dict(sorted(counts.items())))


if __name__ == "__main__":
    main()
