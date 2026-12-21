import HealthBits
import Init.Data.Float.Model

open Aeneas Aeneas.Std Result
open polyfish polyfish.states polyfish.types

namespace StartingUnit
noncomputable section

private def expected (tribe : TribeType) : UnitType :=
  match tribe with
  | .AiMo => .MindBender
  | .Aquarion => .MermaidWarrior
  | .Cymanti => .Shaman
  | .Hoodrick => .Archer
  | .Oumaji => .Rider
  | .Polaris => .Mooni
  | .Quetzali => .Defender
  | .Vengir => .Swordsman
  | _ => .Warrior

/-- Rules v123 (Polytopia-Bot plan 11, row T5): a start unit has its full health, 15 for Quetzali's Defender and
Vengir's Swordsman, 10 for every other. -/
def full_health (tribe : TribeType) : Nat :=
  match tribe with
  | .Quetzali | .Vengir => 15
  | _ => 10

abbrev start := mapgen.final_structure_frame.starting_unit

def correct (tribe : TribeType) (pid : I32) (home : coords.Coords) (u : UnitState) : Prop :=
  u.owner = pid ∧ u.unit_type = expected tribe ∧
  u.coords = home ∧ u.prev_coords = home ∧ u.home_coords = some home ∧
  (Float32.Model.ofBits (UInt32.ofNat u.health.val)).toBits = (Float32.Model.ofNat (full_health tribe)).toBits

theorem starts_total (tribe : TribeType) (pid : I32) (home : coords.Coords) :
    ∃ u, start tribe pid home = ok u ∧ correct tribe pid home u ∧ u.effects = 0#u16 := by
  have health : (Float32.Model.ofBits 0x41200000).toBits =
      (Float32.Model.ofNat 10).toBits := by decide +kernel
  have full : (Float32.Model.ofBits 0x41700000).toBits =
      (Float32.Model.ofNat 15).toBits := by decide +kernel
  simp only [start, mapgen.final_structure_frame.starting_unit,
    UnitState.Insts.CoreDefaultDefault.default, coords.Coords.Insts.CoreDefaultDefault.default,
    coords.Coords.invalid, bind_ok, enum_sets.UnitEffects.Insts.CoreDefaultDefault.default]
  cases tribe <;> simp [correct, expected, full_health, health, full, core.default.DefaultU16.default] <;> rfl

#print axioms starts_total
end
end StartingUnit
