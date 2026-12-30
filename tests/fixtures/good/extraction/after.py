def load():
    return manifest(), read("examples.json")


def manifest():
    try:
        return read("manifest.json")
    except ValueError as error:
        raise InvalidData("Bad manifest") from error
