def wait(source):
    while source.pending():
        source.check_available()
        source.read()
