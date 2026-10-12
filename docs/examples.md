# Examples

Each request below lists the calls a well-behaved agent makes. The output shapes are illustrative; your results depend on your courses.

## "What is due today?"

```text
school(intent="profile")                      # once per conversation, to learn courses and timezone
school(intent="status", mode="today")
```

## "What is missing this week?"

```text
school(intent="status", mode="missing")       # all past-due unsubmitted work, not just this week
school(intent="status", mode="week")          # due this week, with missing and feedback sections
```

## "What is still unfinished?"

```text
school(intent="status", mode="unfinished")    # this week, without submitted, graded, or excused work
```

## "Find the discussion about the water cycle."

```text
school(intent="search", query="water cycle")
school(intent="search", query="water cycle", course="Earth Science")   # when the title is ambiguous
```

## "What changed in my classes since Monday?"

```text
school(intent="changes", from="2026-10-05")
```

The first run creates a baseline and says so. Changes begin with the second run.

## "Read the Lab 4 assignment and tell me what the rubric wants."

```text
school(intent="search", query="Lab 4", course="Biology")          # if the title could match more than one item
school(intent="context", query="course:12/assignment:34")
```

The `context` result is one task packet with instructions, the rubric, dates, submission state, and the format it needs.

## "Find the slides from last week's lecture."

```text
school(intent="resources", query="lecture slides", course="Biology")
```

## "Post my reply to the Week 3 discussion."

```text
school_prepare(actions=[{"op":"reply","target":"course:12/discussion:5","text":"My reply"}])
# The agent shows the preview and asks for approval. Only after "yes":
school_commit(plan="p_0123456789abcdef0123")
```

The commit rechecks Canvas, posts, and reads the post back. If Canvas may have received the post but cannot confirm it, the agent reports that and does not post again.
