import {expect,it} from "vitest";
import {screenBox,smooth} from "./Guide";
it("keeps negative display origins and uses physical edges at mixed DPI",()=>{
  expect(screenBox([-1600,40],1.5,[85,50],[25,10])).toEqual([-1563,55,91,60]);
  expect(screenBox([0,0],2,[10,20],[20,35])).toEqual([20,40,20,30]);
});
it("smooths a trail without moving the end points",()=>{
  expect(smooth([[1,3],[5,7],[9,11]])).toBe("M1 3 Q5 7 7 9 L9 11");
});
