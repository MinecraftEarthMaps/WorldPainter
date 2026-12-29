"""Java-only benchmark driver. Optionally capture inputs for independent replay."""

import json
import shutil
from mc_earth_maps.worldpainter_backend import WorldPainterBackend
from project import generate, parser


def capture_inputs(backend, root, underground="solid_stone"):
    original = backend._run

    def capture(arguments, **kwargs):
        folder = root / "inputs"
        if not folder.exists():
            shutil.copytree(arguments[1], folder)
            (root / "recipe.json").write_text(
                json.dumps(
                    {
                        "args": arguments,
                        "underground": underground,
                        "env": kwargs["extra_env"],
                        "cwd": str(kwargs["cwd"]),
                    },
                    indent=2,
                )
            )
        return original(arguments, **kwargs)

    backend._run = capture


if __name__ == "__main__":
    cli = parser()
    cli.add_argument("--capture", action="store_true")
    args = cli.parse_args()
    backend = WorldPainterBackend()
    if args.capture:
        capture_inputs(backend, args.root.resolve(), args.underground)
    generate(args, backend)
