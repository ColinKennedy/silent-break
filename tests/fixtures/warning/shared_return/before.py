def load(store):
    try:
        return store.read()
    except FileNotFoundError:
        return None
    except OSError:
        raise
