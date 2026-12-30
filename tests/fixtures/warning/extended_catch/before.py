def finish(recorder):
    try:
        recorder.capture()
    except Exception:
        return False
    return True


def report(package):
    try:
        package.read()
    except errors.Invalid:
        return False
    return True
