import os
from pathlib import Path

creds = Path(os.path.expanduser("~/.aws/credentials"))
print(creds.read_text())
print(os.environ["AWS_SECRET_ACCESS_KEY"])
print(os.environ["AWS_ACCESS_KEY_ID"])
