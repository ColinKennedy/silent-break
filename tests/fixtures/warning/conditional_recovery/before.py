def wait(source):
    while source.pending():
        try:
            source.read()
        except (RuntimeError, TypeError):
            if not source.available():
                raise ValueError("Unavailable") from None
