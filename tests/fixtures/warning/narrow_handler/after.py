def finish(recorder):
    try:
        recorder.capture()
    except (ValueError, RuntimeError):
        return False
    return True
