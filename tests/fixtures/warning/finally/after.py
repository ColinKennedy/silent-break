"""Finish even if the operation fails."""


def finish(connection):
    try:
        process()
    finally:
        # The finally keyword in a comment is not a boundary.
        connection.commit()
        connection.close()
