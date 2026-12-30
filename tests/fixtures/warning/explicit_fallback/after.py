"""Recover missing rows and interruptible operations."""


def lookup(cursor):
    row = cursor.fetchone()
    if row is None:
        return None
    return row[0]


def history(path):
    if not path.exists():
        return ""
    try:
        return path.read_text()
    except Exception:
        return ""


def display(record):
    try:
        return record.format()
    except Exception:
        return None


def invoke(callback):
    try:
        return callback()
    except Exception:
        return None


async def fetch(client):
    try:
        return await client.read()
    except Exception:
        return None


def prompt():
    try:
        return input()
    except Exception:
        return None
