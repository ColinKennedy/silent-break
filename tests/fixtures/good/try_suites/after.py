try:
    a()
except (OSError):
    b()
else:
    c()
finally:
    d()
