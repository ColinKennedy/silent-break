def load():
    try:
        return read("manifest.json")
    except ValueError as error:
        raise InvalidData("Bad manifest") from error
