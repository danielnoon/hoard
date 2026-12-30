-- The library's owner is granted sensitive items from the start
-- (docs/design/auth.md#sensitive-items). Their devices still have the switch off.
UPDATE users SET sensitive_granted = 1 WHERE owner = 1;
