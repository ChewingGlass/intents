// What `^1.0.0` resolves to under a minimum version age. The registry and the planner both test it.
// A version is `(major, minor, patch, released_at, removed)`, and `age` is `(minimum, now)`, in unix
// seconds.
[
    Case { versions: &[(1, 0, 0, 0, false), (1, 1, 0, 60, false)], head: Some((1, 1, 0)), age: None, expected: Resolves((1, 1, 0)) },
    Case { versions: &[(1, 0, 0, 0, false), (1, 1, 0, 60, false)], head: Some((1, 1, 0)), age: Some((50, 100)), expected: Resolves((1, 0, 0)) },
    Case { versions: &[(1, 0, 0, 0, false), (1, 1, 0, 60, false)], head: Some((1, 1, 0)), age: Some((40, 100)), expected: Resolves((1, 1, 0)) },
    Case { versions: &[(1, 0, 0, 0, false), (1, 1, 0, 60, false)], head: Some((1, 0, 0)), age: None, expected: Resolves((1, 0, 0)) },
    Case { versions: &[(1, 0, 0, 0, false), (1, 1, 0, 60, false)], head: None, age: None, expected: NotResolved },
    Case { versions: &[(1, 0, 0, 0, false), (1, 1, 0, 60, false)], head: Some((1, 1, 0)), age: Some((50, 10)), expected: TooNew },
    Case {
        versions: &[(1, 0, 0, 0, false), (1, 1, 0, 40, false), (1, 2, 0, 60, false)],
        head: Some((1, 2, 0)),
        age: Some((50, 100)),
        expected: Resolves((1, 1, 0)),
    },
    Case { versions: &[(1, 0, 0, 60, false), (1, 1, 0, 70, false)], head: Some((1, 1, 0)), age: Some((50, 100)), expected: TooNew },
    Case { versions: &[(1, 0, 0, 0, false), (1, 1, 0, 0, true)], head: Some((1, 1, 0)), age: None, expected: Resolves((1, 0, 0)) },
    Case { versions: &[(1, 1, 0, 0, true)], head: Some((1, 1, 0)), age: None, expected: NotResolved },
    Case { versions: &[(1, 0, 0, 60, false), (2, 0, 0, 0, false)], head: Some((2, 0, 0)), age: Some((50, 100)), expected: TooNew },
]
