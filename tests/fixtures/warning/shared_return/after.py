def load(store):
    try:
        return store.read()
    except OSError as error:
        if isinstance(error, FileNotFoundError):
            return None
        raise
