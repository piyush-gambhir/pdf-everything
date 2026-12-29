# Search was down

<table><tr><td>Service</td><td>Search</td></tr><tr><td>Length</td><td>42 minutes</td></tr></table>

## Causes

### RC-1: Critical: full disk

The disk filled with logs.

- Rotation was off
- No alert

### RC-2: Contributing: slow failover

It took **nine** minutes.

### RC-3: Unclear owner

Nobody was paged.

## Actions

| Action | Owner | Due |
|---|---|---|
| Turn rotation on | Team A | Monday |
| Add an alert | Team B | Tuesday |

### Later

```
df -h
```
