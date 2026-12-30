"""Recover missing rows and interruptible operations."""


def lookup(cursor):
    try:
        (value,) = cursor.fetchone()
        return value
    except TypeError:
        return None


def history(path):
    try:
        if path.exists():
            return path.read_text()
    except Exception:
        return ""
    return ""


def display(record):
    try:
        return record.format()
    except:
        return None


def invoke(callback):
    try:
        return callback()
    except:
        return None


async def fetch(client):
    try:
        return await client.read()
    except:
        return None


def prompt():
    try:
        return input()
    except:
        return None
