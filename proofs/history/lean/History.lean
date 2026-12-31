/-! Decisions about one version of a design. A fresh name has no previous verdict. -/
namespace History

inductive Check where
  | outside | formula | measured | diameter | distance | clearance | restsOn | assemblyOrder | motion | independentParts

inductive Status where
  | declared | unchecked | measured | claimed | failed | invalidated
  deriving DecidableEq

def after : Status → Status
  | .declared => .declared
  | .unchecked => .unchecked
  | .invalidated => .invalidated
  | .measured | .claimed | .failed => .invalidated

def edit (c : Check) (previous : Nat → Option Status) (name : Nat) : Status :=
  match c, previous name with
  | .independentParts, _ => .declared
  | _, none | _, some .declared => .unchecked
  | _, some s => after s

theorem edited (c : Check) (previous : Nat → Option Status) (name : Nat) (h : c ≠ .independentParts) :
    edit c previous name = .unchecked ∨ edit c previous name = .invalidated := by
  unfold edit
  cases previous name with
  | none => cases c <;> simp_all
  | some s => cases c <;> cases s <;> simp_all [after]

theorem verdict_lost (s : Status) (h : s ≠ .unchecked) (d : s ≠ .declared) :
    after s = .invalidated := by
  cases s <;> simp_all [after]

def claim : Check → Bool → Option Status
  | .outside, true => some .claimed
  | .outside, false => some .failed
  | _, _ => none

theorem no_injection (c : Check) (b : Bool) (h : c ≠ .outside) :
    claim c b = none := by
  cases c <;> simp_all [claim]

inductive Action where
  | change | answer (holds : Bool)

def step (c : Check) (s : Status) : Action → Status
  | .change => after s
  | .answer b => (claim c b).getD s

theorem declaration_preserved (previous : Nat → Option Status) (name : Nat) (later : List Action) :
    later.foldl (step .independentParts) (edit .independentParts previous name) = .declared := by
  change later.foldl (step .independentParts) .declared = .declared
  induction later with
  | nil => rfl
  | cons a tail ih => cases a <;> exact ih

theorem stays_open (c : Check) (s : Status) (later : List Action) :
    later.foldl (step c) (after s) ≠ .measured := by
  suffices ∀ t : Status, t ≠ .measured → later.foldl (step c) t ≠ .measured from
    this _ (by cases s <;> decide)
  induction later with
  | nil => exact fun _ h => h
  | cons a tail ih =>
    intro t h
    apply ih
    cases a with
    | change => cases t <;> simp [step, after]
    | answer b => cases c <;> cases b <;> simp_all [step, claim]

/-! A solve publishes a value only after every dependency is in the cache.
    A successful run yields a list of publications in that order. -/

abbrev Edge := Nat → Nat → Prop

inductive Published (needs : Edge) : List Nat → Prop where
  | empty : Published needs []
  | push {done n} : Published needs done → (∀ d, needs n d → d ∈ done) →
      n ∉ done → Published needs (n :: done)

theorem ranked {needs : Edge} {done} (ok : Published needs done) :
    ∃ rank : Nat → Nat, ∀ n ∈ done, rank n < done.length ∧
      ∀ d, needs n d → d ∈ done ∧ rank d < rank n := by
  induction ok with
  | empty => exact ⟨fun _ => 0, by simp⟩
  | @push done n _ ready fresh ih =>
    obtain ⟨r, hr⟩ := ih
    refine ⟨fun i => if i = n then done.length else r i, ?_⟩
    intro i inside
    have old : ∀ j ∈ done, j ≠ n := fun j hj eq => fresh (eq ▸ hj)
    rcases List.mem_cons.mp inside with eq | prev
    · subst i
      simp only [ite_true, List.length_cons]
      refine ⟨by omega, ?_⟩
      intro d edge
      have hd := ready d edge
      exact ⟨List.mem_cons_of_mem _ hd, by simpa [old d hd] using (hr d hd).1⟩
    · simp only [old i prev, ite_false, List.length_cons]
      refine ⟨Nat.lt_succ_of_lt (hr i prev).1, ?_⟩
      intro d edge
      obtain ⟨hd, less⟩ := (hr i prev).2 d edge
      exact ⟨List.mem_cons_of_mem _ hd, by simpa [old d hd] using less⟩

inductive Path (edge : Edge) : Nat → Nat → Prop where
  | one {a b} : edge a b → Path edge a b
  | more {a b c} : Path edge a b → edge b c → Path edge a c

theorem no_cycle {needs : Edge} {done n} (ok : Published needs done) (seen : n ∈ done) :
    ¬ Path needs n n := by
  obtain ⟨r, hr⟩ := ranked ok
  have descent : ∀ {a b}, Path needs a b → a ∈ done → b ∈ done ∧ r b < r a := by
    intro a b p
    induction p with
    | one e => exact fun h => (hr _ h).2 _ e
    | more _ e ih =>
      intro h
      obtain ⟨hb, lt⟩ := ih h
      obtain ⟨hc, next⟩ := (hr _ hb).2 _ e
      exact ⟨hc, Nat.lt_trans next lt⟩
  exact fun p => Nat.lt_irrefl _ (descent p seen).2

/-! One row per dependency, with the producer first. The set is a predicate. -/
abbrev Found := Nat → Prop
abbrev Row := Nat × Nat

def scan : List Row → Found → Found
  | [], s => s
  | (a,b) :: rest, s => scan rest (fun n => s n ∨ (n = b ∧ s a))

theorem keeps (rows : List Row) (s : Found) (i : Nat) (h : s i) : scan rows s i := by
  induction rows generalizing s with
  | nil => exact h
  | cons row _ ih => exact ih _ (.inl h)

theorem follows {rows : List Row} {a b} (edge : (a,b) ∈ rows) (s : Found) (h : s a) :
    scan rows s b := by
  induction rows generalizing s with
  | nil => contradiction
  | cons row tail ih =>
    rcases List.mem_cons.mp edge with eq | more
    · subst row
      exact keeps tail _ b (.inr ⟨rfl, h⟩)
    · exact ih more _ (.inl h)

theorem closure {rows : List Row} {s : Found} (stable : ∀ i, scan rows s i → s i)
    {a b} (path : Path (fun i j => (i,j) ∈ rows) a b) (start : s a) : s b := by
  induction path with
  | one e => exact stable _ (follows e s start)
  | more _ e ih => exact stable _ (follows e s ih)

/-- A chain through sketches, features and finally a mate or requirement occurs in scan order -/
inductive Ordered : List Row → Nat → Nat → Prop where
  | here {rows a} : Ordered rows a a
  | skip {rows a b row} : Ordered rows a b → Ordered (row :: rows) a b
  | take {rows a b c} : Ordered rows b c → Ordered ((a,b) :: rows) a c

theorem downstream {rows : List Row} {a b} (p : Ordered rows a b) (s : Found) (h : s a) :
    scan rows s b := by
  induction p generalizing s with
  | here => exact keeps _ _ _ h
  | skip _ ih => exact ih _ (.inl h)
  | take _ ih => exact ih _ (.inr ⟨rfl,h⟩)

inductive Origin where
  | authored | inferred | imported | generated
  deriving DecidableEq

inductive Outcome where
  | preserved | translated | approximated | fixed | unsupported | missing | invalidated

structure Transfer where
  id : Nat
  origin : Origin
  outcome : Outcome

def report (id : Nat) (o : Origin) (loss : Outcome) : Transfer := ⟨id, o, loss⟩

theorem no_upgrade (id : Nat) (o : Origin) (loss : Outcome) (h : o ≠ .authored) :
    (report id o loss).origin ≠ .authored := by
  exact h

def transfers (live : Nat → Bool) (made notes : List Transfer) :=
  made ++ notes.filter (fun t => live t.id)

theorem losses_kept (live : Nat → Bool) (made notes : List Transfer) (t : Transfer) :
    t ∈ transfers live made notes ↔ t ∈ made ∨ (t ∈ notes ∧ live t.id = true) := by
  simp [transfers]

/-! One component for each base unit. The Rust exponent limit can additionally reject a result. -/
abbrev Dimension := Fin 5 → Int

inductive Op where
  | plus | minus | minimum | maximum | times | over

open Classical in
noncomputable def compose (op : Op) (x y : Dimension) (zero : Bool) : Option Dimension :=
  match op with
    | .plus | .minus | .minimum | .maximum => if x = y then some x else none
    | .times => some (fun i => x i + y i)
    | .over => if zero then none else some (fun i => x i - y i)

theorem sound (op : Op) (x y z : Dimension) (zero : Bool) (ok : compose op x y zero = some z) :
    match op with
    | .plus | .minus | .minimum | .maximum => x = y ∧ z = x
    | .times => ∀ i, z i = x i + y i
    | .over => zero = false ∧ ∀ i, z i = x i - y i := by
  unfold compose at ok
  cases op with
  | plus | minus | minimum | maximum =>
    by_cases h : x = y
    · simp [h] at ok
      exact ⟨h, ok.symm.trans h.symm⟩
    · simp [h] at ok
  | times =>
    cases Option.some.inj ok
    exact fun _ => rfl
  | over =>
    cases zero with
    | false =>
      cases Option.some.inj ok
      exact ⟨rfl, fun _ => rfl⟩
    | true => cases ok

-- A dimensionless value split into its integer part and a signed fractional
-- remainder in ticks. The split itself is supplied by the evaluator.
def integer (whole fraction lo hi : Int) : Option Int :=
  if fraction = 0 ∧ lo ≤ whole ∧ whole ≤ hi then some whole else none

theorem count_domain (whole fraction lo hi value : Int) :
    integer whole fraction lo hi = some value ↔
      fraction = 0 ∧ lo ≤ whole ∧ whole ≤ hi ∧ whole = value := by
  unfold integer
  split
  · rename_i h
    exact ⟨fun e => ⟨h.1, h.2.1, h.2.2, Option.some.inj e⟩,
      fun e => congrArg some e.2.2.2⟩
  · rename_i h
    exact ⟨fun e => (by cases e), fun e => False.elim (h ⟨e.1, e.2.1, e.2.2.1⟩)⟩

/-! Exact fixed point units. Compare in trillionths of one tick to avoid rounding the allowance. -/
def slack (largest floor : Nat) := max (floor * 1000000000000) largest

theorem relative_bound (largest floor miss : Nat)
    (accepted : miss * 1000000000000 ≤ slack largest floor) (above : floor < miss) :
    miss * 1000000000000 ≤ largest := by
  unfold slack at accepted
  omega

theorem half_gram : ¬ (500000 * 1000000000000 ≤ slack 500000 0) := by decide

end History
