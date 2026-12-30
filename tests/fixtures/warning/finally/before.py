"""Finish after successful work."""


def finish(connection):
    process()
    connection.commit()
    connection.close()
