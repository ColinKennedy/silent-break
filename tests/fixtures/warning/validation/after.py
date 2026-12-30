"""Read a node and allow a caller to handle a missing value."""


def read(node):
    if node is None:
        raise MissingNode("missing node")
    return node.get_text()
