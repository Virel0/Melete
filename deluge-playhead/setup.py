"""Build with the same Python version as the Deluge daemon."""
from setuptools import setup

setup(
    name="MeletePlayhead",
    version="1.0.0",
    description="Short-lived piece deadlines for Melete watch-only streams",
    packages=["meleteplayhead"],
    entry_points={"deluge.plugin.core": ["MeletePlayhead = meleteplayhead:CorePlugin"]},
)
