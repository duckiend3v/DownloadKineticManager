export type Locale = 'en' | 'vi';

export function isLocale(value: unknown): value is Locale {
  return value === 'en' || value === 'vi';
}

export interface Messages {
  appShort: string;
  appFull: string;
  // TitleBar
  engineReady: string;
  engineDisconnected: string;
  engineConnectedTitle: string;
  engineUnavailableTitle: string;
  searchOrCommand: string;
  openCommandPalette: string;
  switchLanguageLabel: string;
  minimizeWindow: string;
  maximizeWindow: string;
  restoreWindow: string;
  closeWindow: string;
  // Sidebar
  primaryNav: string;
  newDownload: string;
  navOverview: string;
  navAll: string;
  navQueue: string;
  navCompleted: string;
  navFailed: string;
  navSettings: string;
  engineLabel: string;
  activeTransfers: string;
  // Overview
  overviewTitle: string;
  overviewSubtitle: string;
  liveSpeed: string;
  queuedLabel: string;
  completedLabel: string;
  failedActionNeeded: string;
  runningNow: string;
  totalWritten: string;
  reviewErrorDetails: string;
  noFailedTransfers: string;
  aggregateThroughput: string;
  activeTransfersHeading: string;
  recentDownloadsHeading: string;
  viewAll: string;
  noDownloadsTitle: string;
  noDownloadsOverviewDesc: string;
  // Table & filters
  filterPlaceholder: string;
  filterAria: string;
  filterByStateAria: string;
  allStates: string;
  clear: string;
  add: string;
  colFile: string;
  colState: string;
  colProgress: string;
  colSpeed: string;
  colEta: string;
  colWorkers: string;
  dropHere: string;
  dropNothing: string;
  sortAria: string;
  sortNewest: string;
  sortOldest: string;
  sortName: string;
  sortLargest: string;
  sortSmallest: string;
  sortFastest: string;
  sortCustom: string;
  resizeColumn: string;
  colActions: string;
  downloadsListAria: string;
  emptySearchTitle: string;
  emptySearchDesc: string;
  emptyCompletedTitle: string;
  emptyFailedTitle: string;
  emptyDefaultDesc: string;
  // Actions
  pause: string;
  resume: string;
  retry: string;
  renewUrl: string;
  renewUrlResume: string;
  revealInFolder: string;
  openDetailsWindow: string;
  cancel: string;
  cancelKeepPartial: string;
  cancelDeleteFile: string;
  remove: string;
  removeFromList: string;
  moreActions: string;
  closeDetails: string;
  closeDialog: string;
  // Details & chart & segment
  transferThroughput: string;
  peak: string;
  now: string;
  noThroughputSamples: string;
  segmentProgress: string;
  segmentSingular: string;
  segmentPlural: string;
  segRange: string;
  segWritten: string;
  metricFileName: string;
  metricFileSize: string;
  metricDownloadedBytes: string;
  metricCurrentSpeed: string;
  metricAvgSpeed: string;
  metricEta: string;
  metricElapsed: string;
  metricActiveWorkers: string;
  metricRetryInfo: string;
  sourceUrl: string;
  sourceHiddenRestart: string;
  destination: string;
  unknownSize: string;
  detailsTitle: string;
  loadingDetails: string;
  downloadNotFound: string;
  // Queue
  queueTitle: string;
  queueEmpty: string;
  resumeAll: string;
  pauseAll: string;
  moveUp: string;
  moveDown: string;
  // New Download Dialog
  newDownloadTitle: string;
  newDownloadDesc: string;
  sourceUrlLabel: string;
  fileNameLabel: string;
  autoDetectedPlaceholder: string;
  destFolderLabel: string;
  defaultDownloadsPlaceholder: string;
  maxWorkersLabel: string;
  retryBudgetLabel: string;
  expectedShaLabel: string;
  shaPlaceholder: string;
  adaptiveConcurrency: string;
  dynamicSegments: string;
  addToQueue: string;
  startDownload: string;
  starting: string;
  errInvalidUrl: string;
  errWorkersRange: string;
  errRetriesRange: string;
  errShaFormat: string;
  // Renew URL Dialog
  renewUrlTitle: string;
  renewUrlDesc: string;
  resuming: string;
  resumeDownload: string;
  // Settings
  settingsTitle: string;
  settingsSubtitle: string;
  loadingSettings: string;
  languageSection: string;
  languageLabel: string;
  languageDesc: string;
  transfersStorageHeading: string;
  defaultDownloadDir: string;
  ffmpegDirLabel: string;
  ffmpegDirPlaceholder: string;
  ffmpegDirDesc: string;
  concurrentDownloadsLabel: string;
  defaultWorkersLabel: string;
  defaultRetriesLabel: string;
  diskBlockSizeLabel: string;
  bufferBudgetLabel: string;
  progressHzLabel: string;
  adaptiveDesc: string;
  dynamicDesc: string;
  preallocateLabel: string;
  preallocateDesc: string;
  closeToTrayLabel: string;
  closeToTrayDesc: string;
  notifyOnCompleteLabel: string;
  notifyOnCompleteDesc: string;
  settingsNotSaved: string;
  saving: string;
  settingsSaved: string;
  checkingEngine: string;
  engineConnected: string;
  engineUnavailable: string;
  engineSnapshotDesc: string;
  checkAgain: string;
  engineVersion: string;
  platform: string;
  uptimeLastCheck: string;
  // Command Palette
  commandPaletteAria: string;
  commandPlaceholder: string;
  noMatchingCommands: string;
  cmdPauseAll: string;
  cmdResumeAll: string;
  cmdClearCompleted: string;
  cmdGoOverview: string;
  cmdGoAll: string;
  cmdGoQueue: string;
  cmdGoCompleted: string;
  cmdGoFailed: string;
  cmdGoSettings: string;
  cmdSwitchLanguage: string;
  // Toast & misc
  actionFailed: string;
  dismissNotification: string;
  // States
  stateDownloading: string;
  stateProbing: string;
  stateVerifying: string;
  statePausing: string;
  stateQueued: string;
  statePaused: string;
  stateUrlRequired: string;
  stateCompleted: string;
  stateFailed: string;
  stateCancelled: string;
  statePending: string;
}

export const MESSAGES: Record<Locale, Messages> = {
  en: {
    appShort: 'Download Kinetic Manager',
    appFull: 'DKM - Download Kinetic Manager',
    engineReady: 'Engine ready',
    engineDisconnected: 'Disconnected',
    engineConnectedTitle: 'Rust engine connected',
    engineUnavailableTitle: 'Rust engine unavailable',
    searchOrCommand: 'Search or run command…',
    openCommandPalette: 'Open command palette',
    switchLanguageLabel: 'Switch language to Vietnamese',
    minimizeWindow: 'Minimize window',
    maximizeWindow: 'Maximize window',
    restoreWindow: 'Restore window',
    closeWindow: 'Close window',
    primaryNav: 'Primary navigation',
    newDownload: 'New download',
    navOverview: 'Overview',
    navAll: 'All downloads',
    navQueue: 'Queue',
    navCompleted: 'Completed',
    navFailed: 'Failed',
    navSettings: 'Settings',
    engineLabel: 'Engine',
    activeTransfers: 'Active transfers',
    overviewTitle: 'Overview',
    overviewSubtitle: 'Real-time status from the local Rust download engine',
    liveSpeed: 'Live speed',
    queuedLabel: 'Queued',
    completedLabel: 'Completed',
    failedActionNeeded: 'Failed / action needed',
    runningNow: 'running now',
    totalWritten: 'total written',
    reviewErrorDetails: 'Review error details',
    noFailedTransfers: 'No failed transfers',
    aggregateThroughput: 'Aggregate throughput',
    activeTransfersHeading: 'Active transfers',
    recentDownloadsHeading: 'Recent downloads',
    viewAll: 'View all',
    noDownloadsTitle: 'No downloads yet',
    noDownloadsOverviewDesc: 'Add an HTTP or HTTPS URL with Ctrl+N to start transferring files.',
    filterPlaceholder: 'Filter downloads…',
    filterAria: 'Filter downloads',
    filterByStateAria: 'Filter by state',
    allStates: 'All states',
    clear: 'Clear',
    add: 'Add',
    colFile: 'File',
    colState: 'State',
    colProgress: 'Progress',
    colSpeed: 'Speed',
    colEta: 'ETA',
    colWorkers: 'Workers',
    dropHere: 'Drop links or a TXT/CSV list to download',
    dropNothing: 'No http(s) link in what was dropped',
    sortAria: 'Sort downloads',
    sortNewest: 'Newest first',
    sortOldest: 'Oldest first',
    sortName: 'Name A–Z',
    sortLargest: 'Largest first',
    sortSmallest: 'Smallest first',
    sortFastest: 'Fastest first',
    sortCustom: 'Custom order',
    resizeColumn: 'Drag to resize, double-click to reset',
    colActions: 'Actions',
    downloadsListAria: 'Downloads list',
    emptySearchTitle: 'No matching downloads',
    emptySearchDesc: 'Clear the search filter or choose another state.',
    emptyCompletedTitle: 'No completed downloads',
    emptyFailedTitle: 'No failed downloads',
    emptyDefaultDesc: 'Press Ctrl+N to add an HTTP or HTTPS download.',
    pause: 'Pause',
    resume: 'Resume',
    retry: 'Retry',
    renewUrl: 'Renew URL',
    renewUrlResume: 'Renew URL & resume',
    revealInFolder: 'Reveal in folder',
    openDetailsWindow: 'Open details window',
    cancel: 'Cancel',
    cancelKeepPartial: 'Cancel (keep partial)',
    cancelDeleteFile: 'Cancel & delete file',
    remove: 'Remove',
    removeFromList: 'Remove from list',
    moreActions: 'More actions',
    closeDetails: 'Close details',
    closeDialog: 'Close dialog',
    transferThroughput: 'Transfer throughput',
    peak: 'Peak',
    now: 'Now',
    noThroughputSamples: 'No live throughput samples yet',
    segmentProgress: 'Segment progress',
    segmentSingular: 'segment',
    segmentPlural: 'segments',
    segRange: 'Range',
    segWritten: 'Written',
    metricFileName: 'File name',
    metricFileSize: 'File size',
    metricDownloadedBytes: 'Downloaded bytes',
    metricCurrentSpeed: 'Current speed',
    metricAvgSpeed: 'Average speed',
    metricEta: 'ETA',
    metricElapsed: 'Elapsed time',
    metricActiveWorkers: 'Active workers',
    metricRetryInfo: 'Retry information',
    sourceUrl: 'Source URL',
    sourceHiddenRestart: 'Hidden (query URL requires renewal on restart)',
    destination: 'Destination',
    unknownSize: 'Unknown',
    detailsTitle: 'Download details',
    loadingDetails: 'Loading download details…',
    downloadNotFound: 'Download not found.',
    queueTitle: 'Queue',
    queueEmpty: 'Queue is empty. Add downloads to schedule concurrent transfers.',
    resumeAll: 'Resume all',
    pauseAll: 'Pause all',
    moveUp: 'Move up',
    moveDown: 'Move down',
    newDownloadTitle: 'New download',
    newDownloadDesc: 'Submit an HTTP or HTTPS URL to the Rust download engine.',
    sourceUrlLabel: 'Source URL',
    fileNameLabel: 'File name',
    autoDetectedPlaceholder: 'Auto-detected',
    destFolderLabel: 'Destination folder',
    defaultDownloadsPlaceholder: 'Default downloads directory',
    maxWorkersLabel: 'Max workers (1–64)',
    retryBudgetLabel: 'Retry budget (0–20)',
    expectedShaLabel: 'Expected SHA-256 (optional)',
    shaPlaceholder: '64 hexadecimal digits',
    adaptiveConcurrency: 'Adaptive concurrency',
    dynamicSegments: 'Dynamic segments',
    addToQueue: 'Add to queue',
    startDownload: 'Start download',
    starting: 'Starting…',
    errInvalidUrl: 'Enter a valid HTTP or HTTPS URL without embedded credentials.',
    errWorkersRange: 'Workers must be a whole number between 1 and 64.',
    errRetriesRange: 'Retries must be between 0 and 20.',
    errShaFormat: 'SHA-256 must be empty or exactly 64 hexadecimal digits.',
    renewUrlTitle: 'Renew download URL',
    renewUrlDesc: 'Provide a fresh URL to resume',
    resuming: 'Resuming…',
    resumeDownload: 'Resume download',
    settingsTitle: 'Settings',
    settingsSubtitle: 'Configure language, concurrency, disk buffers, throttling, and tray.',
    loadingSettings: 'Loading settings…',
    languageSection: 'Language',
    languageLabel: 'Display language',
    languageDesc: 'Switch interface and system tray language between English and Vietnamese.',
    transfersStorageHeading: 'Transfers & storage',
    defaultDownloadDir: 'Default download directory',
    ffmpegDirLabel: 'FFmpeg folder',
    ffmpegDirPlaceholder: 'Search PATH',
    ffmpegDirDesc:
      'Folder containing ffmpeg.exe and ffprobe.exe, used to merge and verify video and audio streams. DKM does not bundle FFmpeg.',
    concurrentDownloadsLabel: 'Concurrent downloads (1–8)',
    defaultWorkersLabel: 'Default workers (1–64)',
    defaultRetriesLabel: 'Default retries (0–20)',
    diskBlockSizeLabel: 'Disk block size',
    bufferBudgetLabel: 'Buffer budget (MiB)',
    progressHzLabel: 'Progress updates (4–10 Hz)',
    adaptiveDesc: 'Ramp connections based on measured throughput and overload signals.',
    dynamicDesc: 'Enable measured work stealing across uneven connections.',
    preallocateLabel: 'Preallocate disk space',
    preallocateDesc: 'Reserve known file length before writing (opt-in).',
    closeToTrayLabel: 'Close to system tray',
    closeToTrayDesc: 'Keep downloads running when closing the main window.',
    notifyOnCompleteLabel: 'Completion notifications',
    notifyOnCompleteDesc: 'Show toast alerts when transfers complete, fail, or need renewal.',
    settingsNotSaved: 'Not saved:',
    saving: 'Saving…',
    settingsSaved: 'Settings saved.',
    checkingEngine: 'Checking engine…',
    engineConnected: 'Engine connected',
    engineUnavailable: 'Engine unavailable',
    engineSnapshotDesc: 'Direct IPC snapshot from the headless Rust download engine',
    checkAgain: 'Check again',
    engineVersion: 'Engine version',
    platform: 'Platform',
    uptimeLastCheck: 'Uptime at last check',
    commandPaletteAria: 'Command palette',
    commandPlaceholder: 'Type a command or search downloads…',
    noMatchingCommands: 'No matching commands',
    cmdPauseAll: 'Pause all downloads',
    cmdResumeAll: 'Resume all downloads',
    cmdClearCompleted: 'Clear completed list',
    cmdGoOverview: 'Go to Overview',
    cmdGoAll: 'Go to All downloads',
    cmdGoQueue: 'Go to Queue',
    cmdGoCompleted: 'Go to Completed',
    cmdGoFailed: 'Go to Failed',
    cmdGoSettings: 'Go to Settings',
    cmdSwitchLanguage: 'Switch to Tiếng Việt',
    actionFailed: 'Action failed',
    dismissNotification: 'Dismiss notification',
    stateDownloading: 'Downloading',
    stateProbing: 'Probing',
    stateVerifying: 'Verifying',
    statePausing: 'Pausing',
    stateQueued: 'Queued',
    statePaused: 'Paused',
    stateUrlRequired: 'URL required',
    stateCompleted: 'Completed',
    stateFailed: 'Failed',
    stateCancelled: 'Cancelled',
    statePending: 'Pending',
  },
  vi: {
    appShort: 'Download Kinetic Manager',
    appFull: 'DKM - Download Kinetic Manager',
    engineReady: 'Engine sẵn sàng',
    engineDisconnected: 'Mất kết nối',
    engineConnectedTitle: 'Engine Rust đã kết nối',
    engineUnavailableTitle: 'Engine Rust không khả dụng',
    searchOrCommand: 'Tìm hoặc chạy lệnh…',
    openCommandPalette: 'Mở bảng lệnh',
    switchLanguageLabel: 'Chuyển ngôn ngữ sang tiếng Anh',
    minimizeWindow: 'Thu nhỏ cửa sổ',
    maximizeWindow: 'Phóng to cửa sổ',
    restoreWindow: 'Khôi phục cửa sổ',
    closeWindow: 'Đóng cửa sổ',
    primaryNav: 'Điều hướng chính',
    newDownload: 'Tải xuống mới',
    navOverview: 'Tổng quan',
    navAll: 'Tất cả tải xuống',
    navQueue: 'Hàng đợi',
    navCompleted: 'Đã hoàn tất',
    navFailed: 'Lỗi / Cần xử lý',
    navSettings: 'Cài đặt',
    engineLabel: 'Engine',
    activeTransfers: 'Đang tải',
    overviewTitle: 'Tổng quan',
    overviewSubtitle: 'Trạng thái thời gian thực từ engine tải xuống Rust cục bộ',
    liveSpeed: 'Tốc độ hiện tại',
    queuedLabel: 'Đang chờ',
    completedLabel: 'Hoàn tất',
    failedActionNeeded: 'Lỗi / cần xử lý',
    runningNow: 'đang chạy',
    totalWritten: 'tổng đã ghi',
    reviewErrorDetails: 'Xem chi tiết lỗi',
    noFailedTransfers: 'Không có tải xuống lỗi',
    aggregateThroughput: 'Băng thông tổng hợp',
    activeTransfersHeading: 'Đang truyền tải',
    recentDownloadsHeading: 'Tải xuống gần đây',
    viewAll: 'Xem tất cả',
    noDownloadsTitle: 'Chưa có tệp tải xuống',
    noDownloadsOverviewDesc: 'Nhấn Ctrl+N để thêm liên kết HTTP hoặc HTTPS và bắt đầu tải.',
    filterPlaceholder: 'Lọc tải xuống…',
    filterAria: 'Lọc danh sách tải xuống',
    filterByStateAria: 'Lọc theo trạng thái',
    allStates: 'Mọi trạng thái',
    clear: 'Xóa',
    add: 'Thêm',
    colFile: 'Tệp',
    colState: 'Trạng thái',
    colProgress: 'Tiến độ',
    colSpeed: 'Tốc độ',
    colEta: 'ETA',
    colWorkers: 'Luồng',
    dropHere: 'Thả liên kết hoặc danh sách TXT/CSV để tải',
    dropNothing: 'Không có liên kết http(s) trong nội dung vừa thả',
    sortAria: 'Sắp xếp lượt tải',
    sortNewest: 'Mới nhất',
    sortOldest: 'Cũ nhất',
    sortName: 'Tên A–Z',
    sortLargest: 'Lớn nhất',
    sortSmallest: 'Nhỏ nhất',
    sortFastest: 'Nhanh nhất',
    sortCustom: 'Thứ tự tùy chỉnh',
    resizeColumn: 'Kéo để đổi độ rộng, bấm đúp để đặt lại',
    colActions: 'Thao tác',
    downloadsListAria: 'Danh sách tải xuống',
    emptySearchTitle: 'Không tìm thấy tệp phù hợp',
    emptySearchDesc: 'Xóa từ khóa lọc hoặc chọn trạng thái khác.',
    emptyCompletedTitle: 'Chưa có tệp hoàn tất',
    emptyFailedTitle: 'Không có tệp lỗi',
    emptyDefaultDesc: 'Nhấn Ctrl+N để thêm liên kết tải HTTP hoặc HTTPS.',
    pause: 'Tạm dừng',
    resume: 'Tiếp tục',
    retry: 'Thử lại',
    renewUrl: 'Gia hạn URL',
    renewUrlResume: 'Gia hạn URL & tiếp tục',
    revealInFolder: 'Mở trong thư mục',
    openDetailsWindow: 'Mở cửa sổ chi tiết',
    cancel: 'Hủy',
    cancelKeepPartial: 'Hủy (giữ tệp tạm)',
    cancelDeleteFile: 'Hủy & xóa tệp',
    remove: 'Xóa',
    removeFromList: 'Xóa khỏi danh sách',
    moreActions: 'Thêm thao tác',
    closeDetails: 'Đóng chi tiết',
    closeDialog: 'Đóng hộp thoại',
    transferThroughput: 'Tốc độ truyền tải',
    peak: 'Đỉnh',
    now: 'Hiện tại',
    noThroughputSamples: 'Chưa có mẫu tốc độ trực tiếp',
    segmentProgress: 'Tiến độ phân đoạn',
    segmentSingular: 'phân đoạn',
    segmentPlural: 'phân đoạn',
    segRange: 'Phạm vi',
    segWritten: 'Đã ghi',
    metricFileName: 'Tên tệp',
    metricFileSize: 'Kích thước',
    metricDownloadedBytes: 'Đã tải',
    metricCurrentSpeed: 'Tốc độ hiện tại',
    metricAvgSpeed: 'Tốc độ trung bình',
    metricEta: 'Thời gian còn lại',
    metricElapsed: 'Thời gian đã chạy',
    metricActiveWorkers: 'Luồng hoạt động',
    metricRetryInfo: 'Thông tin thử lại',
    sourceUrl: 'URL nguồn',
    sourceHiddenRestart: 'Đã ẩn (URL có query cần gia hạn khi mở lại)',
    destination: 'Đích lưu',
    unknownSize: 'Không rõ',
    detailsTitle: 'Chi tiết tải xuống',
    loadingDetails: 'Đang tải thông tin chi tiết…',
    downloadNotFound: 'Không tìm thấy tác vụ tải xuống.',
    queueTitle: 'Hàng đợi',
    queueEmpty: 'Hàng đợi trống. Thêm liên kết để sắp xếp tải xuống đồng thời.',
    resumeAll: 'Tiếp tục tất cả',
    pauseAll: 'Tạm dừng tất cả',
    moveUp: 'Đẩy lên',
    moveDown: 'Đẩy xuống',
    newDownloadTitle: 'Tải xuống mới',
    newDownloadDesc: 'Gửi URL HTTP hoặc HTTPS đến engine tải xuống Rust.',
    sourceUrlLabel: 'URL nguồn',
    fileNameLabel: 'Tên tệp',
    autoDetectedPlaceholder: 'Tự động phát hiện',
    destFolderLabel: 'Thư mục lưu',
    defaultDownloadsPlaceholder: 'Thư mục tải xuống mặc định',
    maxWorkersLabel: 'Số luồng tối đa (1–64)',
    retryBudgetLabel: 'Số lần thử lại (0–20)',
    expectedShaLabel: 'SHA-256 kỳ vọng (tùy chọn)',
    shaPlaceholder: '64 ký tự thập lục phân',
    adaptiveConcurrency: 'Tự động điều chỉnh luồng',
    dynamicSegments: 'Phân đoạn động',
    addToQueue: 'Thêm vào hàng đợi',
    startDownload: 'Bắt đầu tải',
    starting: 'Đang bắt đầu…',
    errInvalidUrl: 'Nhập URL HTTP hoặc HTTPS hợp lệ không chứa thông tin đăng nhập.',
    errWorkersRange: 'Số luồng phải là số nguyên từ 1 đến 64.',
    errRetriesRange: 'Số lần thử lại phải từ 0 đến 20.',
    errShaFormat: 'SHA-256 phải để trống hoặc đúng 64 ký tự thập lục phân.',
    renewUrlTitle: 'Gia hạn URL tải xuống',
    renewUrlDesc: 'Cung cấp URL mới để tiếp tục tải',
    resuming: 'Đang tiếp tục…',
    resumeDownload: 'Tiếp tục tải',
    settingsTitle: 'Cài đặt',
    settingsSubtitle: 'Cấu hình ngôn ngữ, đa luồng, bộ đệm ổ đĩa, tần suất cập nhật và khay.',
    loadingSettings: 'Đang tải cài đặt…',
    languageSection: 'Ngôn ngữ',
    languageLabel: 'Ngôn ngữ hiển thị',
    languageDesc: 'Chuyển đổi giao diện và menu khay hệ thống giữa Tiếng Anh và Tiếng Việt.',
    transfersStorageHeading: 'Tải xuống & lưu trữ',
    defaultDownloadDir: 'Thư mục tải xuống mặc định',
    ffmpegDirLabel: 'Thư mục FFmpeg',
    ffmpegDirPlaceholder: 'Tìm trong PATH',
    ffmpegDirDesc:
      'Thư mục chứa ffmpeg.exe và ffprobe.exe, dùng để ghép và kiểm tra luồng video, âm thanh. DKM không kèm sẵn FFmpeg.',
    concurrentDownloadsLabel: 'Tải đồng thời (1–8)',
    defaultWorkersLabel: 'Số luồng mặc định (1–64)',
    defaultRetriesLabel: 'Thử lại mặc định (0–20)',
    diskBlockSizeLabel: 'Kích thước block ổ đĩa',
    bufferBudgetLabel: 'Bộ đệm tối đa (MiB)',
    progressHzLabel: 'Cập nhật tiến độ (4–10 Hz)',
    adaptiveDesc: 'Tự động tăng giảm kết nối theo tốc độ đo thực tế và tín hiệu quá tải.',
    dynamicDesc: 'Bật chia lại phân đoạn khi các kết nối có tốc độ chênh lệch.',
    preallocateLabel: 'Cấp phát trước dung lượng',
    preallocateDesc: 'Giữ chỗ dung lượng tệp trước khi ghi (tùy chọn).',
    closeToTrayLabel: 'Thu xuống khay hệ thống',
    closeToTrayDesc: 'Giữ tải xuống chạy nền khi đóng cửa sổ chính.',
    notifyOnCompleteLabel: 'Thông báo hoàn tất',
    notifyOnCompleteDesc: 'Hiện thông báo khi tải hoàn tất, lỗi hoặc cần gia hạn URL.',
    settingsNotSaved: 'Chưa lưu được:',
    saving: 'Đang lưu…',
    settingsSaved: 'Đã lưu cài đặt.',
    checkingEngine: 'Đang kiểm tra engine…',
    engineConnected: 'Engine đã kết nối',
    engineUnavailable: 'Engine không khả dụng',
    engineSnapshotDesc: 'Ảnh chụp IPC trực tiếp từ engine tải xuống Rust',
    checkAgain: 'Kiểm tra lại',
    engineVersion: 'Phiên bản engine',
    platform: 'Nền tảng',
    uptimeLastCheck: 'Thời gian hoạt động',
    commandPaletteAria: 'Bảng lệnh',
    commandPlaceholder: 'Nhập lệnh hoặc tìm tệp tải xuống…',
    noMatchingCommands: 'Không có lệnh phù hợp',
    cmdPauseAll: 'Tạm dừng tất cả tải xuống',
    cmdResumeAll: 'Tiếp tục tất cả tải xuống',
    cmdClearCompleted: 'Xóa danh sách đã hoàn tất',
    cmdGoOverview: 'Đi đến Tổng quan',
    cmdGoAll: 'Đi đến Tất cả tải xuống',
    cmdGoQueue: 'Đi đến Hàng đợi',
    cmdGoCompleted: 'Đi đến Đã hoàn tất',
    cmdGoFailed: 'Đi đến Lỗi / Cần xử lý',
    cmdGoSettings: 'Đi đến Cài đặt',
    cmdSwitchLanguage: 'Chuyển sang English',
    actionFailed: 'Thao tác thất bại',
    dismissNotification: 'Đóng thông báo',
    stateDownloading: 'Đang tải',
    stateProbing: 'Đang dò',
    stateVerifying: 'Đang xác minh',
    statePausing: 'Đang tạm dừng',
    stateQueued: 'Đang chờ',
    statePaused: 'Tạm dừng',
    stateUrlRequired: 'Cần URL mới',
    stateCompleted: 'Hoàn tất',
    stateFailed: 'Lỗi',
    stateCancelled: 'Đã hủy',
    statePending: 'Chờ xử lý',
  },
};

export function getMessages(locale: Locale): Messages {
  return MESSAGES[locale];
}

export function formatStateLabel(state: string, locale: Locale): string {
  const m = MESSAGES[locale];
  switch (state) {
    case 'Downloading':
      return m.stateDownloading;
    case 'Probing':
      return m.stateProbing;
    case 'Verifying':
      return m.stateVerifying;
    case 'Pausing':
      return m.statePausing;
    case 'Queued':
      return m.stateQueued;
    case 'Paused':
      return m.statePaused;
    case 'UrlRequired':
      return m.stateUrlRequired;
    case 'Completed':
      return m.stateCompleted;
    case 'Failed':
      return m.stateFailed;
    case 'Cancelled':
      return m.stateCancelled;
    case 'Pending':
      return m.statePending;
    default:
      return state;
  }
}
