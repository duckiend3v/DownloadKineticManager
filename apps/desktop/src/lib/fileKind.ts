/** Broad kind of a file, from its extension, for the list icon. */
export type FileKind = 'video' | 'audio' | 'archive' | 'document' | 'program' | 'image' | 'other';

const KINDS: Record<Exclude<FileKind, 'other'>, string[]> = {
  video: [
    'mp4',
    'mkv',
    'webm',
    'mov',
    'avi',
    'wmv',
    'flv',
    'm4v',
    'ts',
    'm2ts',
    '3gp',
    'mpg',
    'mpeg',
  ],
  audio: ['mp3', 'm4a', 'aac', 'flac', 'wav', 'ogg', 'opus', 'wma', 'alac'],
  archive: ['zip', 'rar', '7z', 'tar', 'gz', 'tgz', 'bz2', 'xz', 'zst', 'iso', 'cab'],
  document: [
    'pdf',
    'doc',
    'docx',
    'xls',
    'xlsx',
    'ppt',
    'pptx',
    'txt',
    'csv',
    'odt',
    'ods',
    'rtf',
    'epub',
    'md',
    'json',
  ],
  program: [
    'exe',
    'msi',
    'msix',
    'appx',
    'apk',
    'dmg',
    'pkg',
    'deb',
    'rpm',
    'bat',
    'cmd',
    'ps1',
    'jar',
  ],
  image: ['jpg', 'jpeg', 'png', 'gif', 'webp', 'bmp', 'svg', 'heic', 'tif', 'tiff', 'avif', 'ico'],
};
const BY_EXT = new Map<string, FileKind>(
  Object.entries(KINDS).flatMap(([kind, exts]) => exts.map((e) => [e, kind as FileKind])),
);

export function fileKind(name: string): FileKind {
  const dot = name.lastIndexOf('.');
  if (dot <= 0 || dot === name.length - 1) return 'other';
  return BY_EXT.get(name.slice(dot + 1).toLowerCase()) ?? 'other';
}
