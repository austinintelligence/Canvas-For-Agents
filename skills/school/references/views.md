# Canvas reads

Use `status` for lists, `context` for one assignment, `resources` for course material, and `raw` only for an uncommon same-origin read. Exact links/references beat fuzzy search.

Common status scopes are `today`, `new`, `grades`, `missing`, `overdue`, `week`, and `unfinished`. A title alone is not enough when two assignments match; resolve by course, date, or reference.

Assignment `context` always returns one typed task packet with instructions, rubric, dates, submission evidence, readiness, placement, resources, route, and missing inputs. It intentionally has no detail tier or field-selection knob.

The generic internal/CLI entity reader still supports `brief`, `detail`, `context`, and `full` views. Use `brief` for lists, `detail` for core fields, `context` for related academic material, and `full` only for archival/debug work. Field selection belongs to generic/raw reads, not task compilation.
