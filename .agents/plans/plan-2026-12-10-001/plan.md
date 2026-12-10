# Diplomacy Module — Implementation Plan

## Objective

Implement the diplomacy subsystem (Module E) of the Backstabber ship, providing alliance management, opponent
reliability assessment, outgoing message policies and ally risk evaluation.

The module must provide diplomatic recommendations without directly executing actions. Final decisions and action
submission remain the responsibility of Brain and Agent.

## Implementation Steps

### E1 — Alliance State

- Reuse the alliance state maintained by ShipMemory.
- Access the current ally and incoming and outgoing alliance proposals.
- Avoid duplicating persistent state across modules.

### E2 — Alliance Advice

- Define the AllianceAdvice enum.
- Evaluate incoming alliance proposals.
- Identify suitable candidates for outgoing proposals.
- Prioritize incoming proposals over new outgoing proposals.
- Exclude sunk, aggressive or already allied opponents.
- Prevent additional outgoing proposals while one is pending.

### E3 — Opponent Reliability

- Reuse the reliability information provided by ClueInfos.
- Assign a neutral reliability score to unknown opponents.
- Prioritize reliability over distance when selecting alliance candidates.
- Use distance as a tie-breaking criterion.
- Avoid maintaining a separate reputation system.

### E4 — Outbox

Implement an outgoing message container that enforces the following constraints:

- A maximum of three letters per submission.
- A maximum of four clues per letter.
- A maximum of 256 characters per message.
- Valid recipients belonging to the ship roster.
- No messages addressed to our own ship.

Invalid letters must be rejected without affecting previously accepted letters.

### E5 — Message Policies

Define a MessagePolicy trait and implement three policies:

- NoMessages: produces no outgoing messages.
- RequestInformation: requests information from the current ally.
- FalseSignals: sends potentially misleading clues to a visible non-allied opponent.

Use dynamic dispatch to allow the caller to select a messaging policy without changing the Outbox implementation.

### E6 — Ally Risk Assessment

Evaluate the potential risk associated with the current ally using:

- Ally identifier.
- Known distance.
- Direct mutual visibility.
- Last observed attack against our ship.

Represent unavailable information using Option.

### Diplomatic Report

Combine alliance recommendations and ally risk information into a DiplomaticReport.

Expose the report and the necessary messaging interfaces to the other ship modules through crate-level visibility.

## Testing Strategy

Implement unit and integration tests covering:

- Alliance selection and opponent filtering.
- Reliability and distance-based prioritization.
- Outbox validation and boundary conditions.
- Message policy behaviour.
- Ally visibility and historical aggression.
- Diplomatic report construction.

## Validation

Run the following commands before committing:

- cargo test -p ship diplomacy::tests
- cargo test -p ship
- cargo clippy -p ship --all-targets -- -W clippy::pedantic
- cargo fmt --all -- --check

Only modify files belonging to the assigned development tasks.

## Documentation Note

This plan was reconstructed retrospectively from the development discussion and implementation. It describes the
approach followed during development but was not formally recorded before implementation began.