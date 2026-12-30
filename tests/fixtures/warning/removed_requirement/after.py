"""Only publishing and updating lose a requirement on an unchanged call."""


def publish(send, ready, permitted):
    if permitted:
        send()


def update(save, blocked, changed):
    if not blocked:
        save()


def direct(deliver, ready, permitted):
    if not ready:
        return
    if permitted:
        deliver()


def alternate(alert, ready, permitted):
    if not ready:
        return
    elif permitted:
        alert()


def nested(commit, ready, permitted):
    if ready:
        if permitted:
            commit()


def redundant(upload, ready, permitted, connected):
    if not permitted or not connected:
        return
    if ready:
        upload()


def replace(write, ready, permitted):
    if ready:
        write("final")
