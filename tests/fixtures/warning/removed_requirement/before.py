"""A message needs permission and a record needs a valid change."""


def publish(send, ready, permitted):
    if ready and permitted:
        send()


def update(save, blocked, changed):
    if not blocked and changed:
        save()


def direct(deliver, ready, permitted):
    if ready and permitted:
        deliver()


def alternate(alert, ready, permitted):
    if ready and permitted:
        alert()


def nested(commit, ready, permitted):
    if ready and permitted:
        commit()


def redundant(upload, ready, permitted, connected):
    if not permitted or not connected:
        return
    if ready and permitted:
        upload()


def replace(write, ready, permitted):
    if ready and permitted:
        write("draft")
