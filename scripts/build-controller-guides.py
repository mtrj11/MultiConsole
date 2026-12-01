"""Compatibility entry point for the downloaded controller model renderer.
See resources/controller-guides/REFERENCES.md for provenance and input setup.
"""
import os, runpy
runpy.run_path(os.path.join(os.path.dirname(__file__), 'render-downloaded-controller-guides.py'), run_name='__main__')
