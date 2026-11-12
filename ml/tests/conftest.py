import sys
from pathlib import Path

# Let tests `import synth` (the synthetic-signal helpers next to them).
sys.path.insert(0, str(Path(__file__).parent))
