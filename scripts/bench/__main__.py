"""Run the user-facing suite with python3 scripts/bench [--focus edit|query|io]."""
if __package__:
    from .journeys import main
else:
    from journeys import main


if __name__ == "__main__":
    main()
