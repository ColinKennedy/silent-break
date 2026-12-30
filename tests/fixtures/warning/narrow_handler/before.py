def finish(recorder):
    try:
        recorder.capture()
    except Exception:
        return False
    return True
