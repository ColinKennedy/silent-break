def finish(recorder):
    try:
        recorder.capture()
    except (Exception, *EXITS):
        return False
    return True


def report(package):
    try:
        package.read()
    except (errors.Invalid, errors.Missing):
        return False
    return True
