"""The storage library defines the exception hierarchy outside this file."""

from storage import CorruptRecord, ReadError


def load_record(store, key):
    try:
        return store.read(key)
    except CorruptRecord:
        return None
