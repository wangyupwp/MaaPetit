/** 按页面所选账号保存，账号切换时重新加载。 */
import { create } from 'zustand';
import { PLANTING_LEVELS, RADIANT_PITY_TABLE } from '@/catalog/cropPlantingData';
import { createProgressRecord, createWorkingCopy } from '@/records/device';

interface CropNotes {
  readonly plantingLevel: number;
  /** 连着出了几个普通果王：越多，下一个越可能是焕彩的 */
  readonly pityCount: number;
}

interface CropNotesStore extends CropNotes {
  setLevel: (level: number) => void;
  setPity: (count: number) => void;
}

const within = (stored: unknown, least: number, most: number, otherwise: number) =>
  (typeof stored === 'number' ? Math.max(least, Math.min(most, Math.trunc(stored))) : otherwise);

const saved = createProgressRecord<CropNotes>('maapetit-crop-meta-v1', {
  read: (stored) => {
    const { plantingLevel, pityCount } = Object(stored) as Partial<Record<keyof CropNotes, unknown>>;
    return { plantingLevel: within(plantingLevel, 1, PLANTING_LEVELS.length, 6), pityCount: within(pityCount, 0, RADIANT_PITY_TABLE.length - 1, 0) };
  },
});

export const useCropNotes = create<CropNotesStore>((set) => {
  const notes = createWorkingCopy(saved, (now) => set(now));
  return {
    ...notes.read(),
    setLevel: (plantingLevel) => notes.change((now) => ({ ...now, plantingLevel })),
    setPity: (pityCount) => notes.change((now) => ({ ...now, pityCount })),
  };
});
